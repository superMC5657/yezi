use super::exe::ExeRole;
pub use super::exe::{has_explicit_installer_keyword, is_uninstaller};
use super::vocab::{
    archive_os, contains_word, detect_explicit_os, is_bare_binary_platform_token,
    normalize_template_key, strip_asset_extension, tail_has_bare_binary_platform_token,
    target_arch, DetectedArch, DetectedOs, OsConfidence,
};
use yezi_model::AssetKind;

const NON_BINARY_BARE_NAMES: &[&str] = &[
    "readme",
    "license",
    "licence",
    "copying",
    "changelog",
    "changes",
    "authors",
    "contributors",
    "notice",
    "makefile",
    "dockerfile",
    "rakefile",
    "gemfile",
    "procfile",
];

const BARE_BINARY_SUFFIX_FILLERS: &[&str] = &["unknown", "pc", "apple", "static", "glibc"];

pub(crate) fn is_checksum_or_signature(name_lower: &str) -> bool {
    [".sha256", ".sha512", ".sha1", ".md5", ".sig", ".asc"]
        .iter()
        .any(|suffix| name_lower.ends_with(suffix))
        || name_lower.contains("checksum")
        || name_lower.contains("sha256sum")
        || name_lower.contains("sha512sum")
        || name_lower.contains("md5sum")
}

/// 判断文件名是否为排除的校验和、签名或轻量元数据文件。
pub fn is_excluded_signature_or_text(name_lower: &str) -> bool {
    is_checksum_or_signature(name_lower)
        || [
            ".txt",
            ".md",
            ".json",
            ".yml",
            ".yaml",
            ".xml",
            ".sbom",
            ".blockmap",
            ".zsync",
        ]
        .iter()
        .any(|suffix| name_lower.ends_with(suffix))
}

/// 判断文件名是否为 macOS `.app` 打包的 tar 归档（属于二进制分发包，非源码包）。
pub fn is_app_bundle_tarball(name_lower: &str) -> bool {
    name_lower.ends_with(".app.tar.gz")
        || name_lower.ends_with(".app.tgz")
        || name_lower.ends_with(".app.tar.xz")
        || name_lower.ends_with(".app.tar")
}

fn is_symbol_archive(stem: &str) -> bool {
    [
        "symbols",
        "debugsymbols",
        "debuginfo",
        "dsym",
        "dsyms",
        "pdb",
        "pdbs",
    ]
    .iter()
    .any(|word| contains_word(stem, word))
}

/// 是否为 tarball 扩展名（包含 `.tar.bz2` 等不支持解压的后缀，后者另在 `classify_single` 中归为 `AssetKind::Other` 拦截）。
pub(crate) fn is_tar_archive(name_lower: &str) -> bool {
    name_lower.ends_with(".tar.gz")
        || name_lower.ends_with(".tar.xz")
        || name_lower.ends_with(".tar.bz2")
        || name_lower.ends_with(".tgz")
        || name_lower.ends_with(".tar")
}

/// 是否带有显式源码包命名标记（`source`/`sources`/`-src.`/`_src.` 等）。
pub(crate) fn has_explicit_source_marker(name_lower: &str) -> bool {
    name_lower.contains("source")
        || name_lower.contains("sources")
        || name_lower.contains("-src.")
        || name_lower.contains("_src.")
        || name_lower.contains(".src.")
        || name_lower.starts_with("src.")
        || name_lower.starts_with("src-")
        || name_lower.contains("src-")
        || name_lower.ends_with("-src.zip")
        || name_lower.ends_with("_src.zip")
}

/// 单独的 tar 文件缺少平台或架构时按源码处理，除非它是明确的 macOS 应用包。
pub fn is_source_package(name_lower: &str) -> bool {
    if has_explicit_source_marker(name_lower) {
        return true;
    }
    is_tar_archive(name_lower)
        && ParsedAsset::parse(name_lower, true)
            .classification
            .needs_tar_evidence()
}

fn has_trailing_file_extension(name_lower: &str) -> bool {
    let Some(dot_pos) = name_lower.rfind('.') else {
        return false;
    };
    let tail = &name_lower[dot_pos + 1..];
    if tail.is_empty() {
        return true;
    }
    if tail.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if tail_has_bare_binary_platform_token(tail) {
        return false;
    }
    true
}

fn is_bare_binary_suffix_token(tok: &str) -> bool {
    if is_bare_binary_platform_token(tok) || BARE_BINARY_SUFFIX_FILLERS.contains(&tok) {
        return true;
    }
    let digits = tok.strip_prefix('v').unwrap_or(tok);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

fn has_only_platform_suffix(name_lower: &str) -> bool {
    let tokens: Vec<&str> = name_lower
        .split(['-', '_', '.'])
        .filter(|t| !t.is_empty())
        .collect();
    let Some(first_platform) = tokens.iter().position(|t| is_bare_binary_platform_token(t)) else {
        return false;
    };
    first_platform > 0
        && tokens[first_platform..]
            .iter()
            .all(|t| is_bare_binary_suffix_token(t))
}

fn is_bare_binary(name_lower: &str) -> bool {
    let trimmed = name_lower.trim();
    !trimmed.is_empty()
        && !trimmed.starts_with('.')
        && !NON_BINARY_BARE_NAMES
            .iter()
            .any(|doc| contains_word(trimmed, doc))
        && !["checksum", "sha256", "sha512", "sha1", "md5"]
            .iter()
            .any(|word| trimmed.contains(word))
        && !has_trailing_file_extension(trimmed)
        && has_only_platform_suffix(trimmed)
}

/// 阶段 1 单资产分类中间结果（保留置信度与模板键，供 Stage 2 集合上下文消歧使用）。
#[derive(Debug, Clone)]
pub struct SingleClassification {
    pub kind: AssetKind,
    pub is_msix: bool,
    pub os: DetectedOs,
    pub os_confidence: OsConfidence,
    pub arch: DetectedArch,
    pub arch_explicit: bool,
    pub stem_lower: String,
    pub template_key: String,
    pub is_tar_archive: bool,
}

impl SingleClassification {
    pub fn arch_str(&self) -> &'static str {
        if self.kind == AssetKind::Apk
            && !self.arch_explicit
            && self.arch == DetectedArch::Universal
        {
            "arm64-v8a"
        } else {
            self.arch.as_str()
        }
    }

    /// 转换为持久化/前端使用的 `(kind, os, arch)` 字符串三元组。
    pub fn to_fields(&self) -> (String, String, String) {
        let kind_str = match &self.kind {
            AssetKind::Other if self.is_msix => "setup_exe",
            other => other.as_str(),
        };
        let os_str = if self.os == DetectedOs::Unknown && self.is_msix {
            "windows"
        } else {
            self.os.as_str()
        };
        (
            kind_str.to_string(),
            os_str.to_string(),
            self.arch_str().to_string(),
        )
    }

    pub fn is_supported_desktop_or_mobile_installer(&self) -> bool {
        self.os != DetectedOs::NonDesktop && (self.kind != AssetKind::Other || self.is_msix)
    }

    fn needs_tar_evidence(&self) -> bool {
        self.is_tar_archive
            && self.os_confidence != OsConfidence::Hard
            && !(self.os_confidence == OsConfidence::Explicit
                && self.os.is_desktop()
                && self.arch_explicit)
    }

    fn admission(&self, name: &str, size_ok: bool, manual: bool) -> Admission {
        let archive = manual
            || matches!(
                self.kind,
                AssetKind::PortableZip | AssetKind::PortableTarball
            );
        if !size_ok
            || is_excluded_signature_or_text(name)
            || has_explicit_source_marker(name)
            || (archive && is_symbol_archive(&self.stem_lower))
        {
            return Admission::Excluded;
        }
        if manual {
            return if contains_word(name, "debug")
                || contains_word(name, "src")
                || self.needs_tar_evidence()
            {
                Admission::Excluded
            } else {
                Admission::DownloadOnly
            };
        }
        if !self.is_supported_desktop_or_mobile_installer() {
            Admission::Excluded
        } else if self.needs_tar_evidence() {
            Admission::PendingTar
        } else {
            Admission::Installable
        }
    }
}

/// 文件名给出的初步用途。只有未定的 tar 包能被同版精确匹配解除限制。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    Excluded,
    PendingTar,
    DownloadOnly,
    Installable,
}

pub(crate) struct ParsedAsset {
    pub lower: String,
    pub classification: SingleClassification,
    pub exe: Option<ExeRole>,
    pub admission: Admission,
}

impl ParsedAsset {
    pub fn is_installer(&self) -> bool {
        self.admission == Admission::Installable
    }

    pub fn is_visible(&self) -> bool {
        matches!(
            self.admission,
            Admission::Installable | Admission::DownloadOnly
        )
    }

    /// 扩展名决定强格式。普通归档才需要按名称和同版文件推断平台。
    pub fn parse(filename: &str, size_ok: bool) -> Self {
        use AssetKind as Kind;
        use DetectedOs as Os;
        use OsConfidence as Confidence;

        let lower = filename.to_lowercase();
        let (stem, ext) = strip_asset_extension(&lower);
        let exe = (ext == ".exe").then(|| ExeRole::parse(filename, stem));
        let is_msix = super::vocab::is_windows_app_package(&lower);
        let manual = matches!(ext, ".7z" | ".rar" | ".tar.bz2");
        let hard = |kind, os| (kind, os, Confidence::Hard);
        let (kind, os, os_confidence) = match ext {
            ".msi" => hard(Kind::Msi, Os::Windows),
            ".exe" if exe == Some(ExeRole::Uninstaller) => hard(Kind::Other, Os::Windows),
            ".exe" if exe == Some(ExeRole::Portable) => hard(Kind::PortableBinary, Os::Windows),
            ".exe" => hard(Kind::SetupExe, Os::Windows),
            _ if is_msix => hard(Kind::Other, Os::Windows),
            ".deb" => hard(Kind::Deb, Os::Linux),
            ".rpm" => hard(Kind::Rpm, Os::Linux),
            ".appimage" => hard(Kind::AppImage, Os::Linux),
            ".dmg" => hard(Kind::Dmg, Os::MacOS),
            ".pkg" => hard(Kind::Pkg, Os::MacOS),
            ".apk" => hard(Kind::Apk, Os::Android),
            ".app.zip" => hard(Kind::PortableZip, Os::MacOS),
            _ if is_app_bundle_tarball(&lower) => hard(Kind::PortableTarball, Os::MacOS),
            ".zip" | ".tar.gz" | ".tar.xz" | ".tgz" | ".tar" => {
                let (kind, fallback) = if ext == ".zip" {
                    (Kind::PortableZip, Os::Windows)
                } else {
                    (Kind::PortableTarball, Os::Linux)
                };
                let target = archive_os(stem).or_else(|| {
                    // Mac…App.zip 使用驼峰命名，要求前后两个标记同时存在。
                    (ext == ".zip"
                        && stem.ends_with("app")
                        && filename
                            .strip_prefix("Mac")
                            .is_some_and(|tail| tail.starts_with(char::is_uppercase)))
                    .then_some(Os::MacOS)
                });
                match target {
                    Some(Os::NonDesktop) => (Kind::Other, Os::NonDesktop, Confidence::Explicit),
                    Some(target) => (kind, target, Confidence::Explicit),
                    None => (kind, fallback, Confidence::WeakDefault),
                }
            }
            _ if manual => match archive_os(stem) {
                Some(target) => (Kind::Other, target, Confidence::Explicit),
                None => (Kind::Other, Os::Unknown, Confidence::None),
            },
            ".spk" | ".fpk" | ".flatpak" | ".pacman" => {
                (Kind::Other, Os::NonDesktop, Confidence::Explicit)
            }
            _ => match detect_explicit_os(&lower) {
                Some(target @ (Os::Linux | Os::MacOS)) if is_bare_binary(&lower) => {
                    (Kind::PortableBinary, target, Confidence::Explicit)
                }
                _ => (Kind::Other, Os::Unknown, Confidence::None),
            },
        };

        let arch = target_arch(stem, os);
        let classification = SingleClassification {
            kind,
            is_msix,
            os,
            os_confidence,
            arch: arch.arch,
            arch_explicit: arch.explicit,
            stem_lower: stem.to_owned(),
            template_key: normalize_template_key(stem),
            is_tar_archive: is_tar_archive(&lower),
        };
        let admission = classification.admission(&lower, size_ok, manual);
        Self {
            lower,
            classification,
            exe,
            admission,
        }
    }
}

/// 单文件分类不假定有其他同版文件。
pub fn classify_single(filename: &str) -> SingleClassification {
    ParsedAsset::parse(filename, true).classification
}

/// 兼容单文件分类接口，返回 `(AssetKind, os, arch)`。
/// `.msix` 保持 `AssetKind::Other` / `"all"` 以兼容既有调用契约；需字符串字段时使用 [`classify_asset_fields`]。
pub fn classify_asset(filename: &str) -> (AssetKind, &'static str, &'static str) {
    let c = classify_single(filename);
    if c.is_msix {
        return (AssetKind::Other, "all", "universal");
    }
    let os_str = if c.os == DetectedOs::NonDesktop {
        "all"
    } else {
        c.os.as_str()
    };
    let arch_str = if c.kind == AssetKind::Other {
        "universal"
    } else {
        c.arch_str()
    };
    (c.kind, os_str, arch_str)
}

/// 单资产字符串字段分类入口，`.msix` 映射为 `("setup_exe", "windows", arch)`。
pub fn classify_asset_fields(filename: &str) -> (String, String, String) {
    classify_single(filename).to_fields()
}

/// 单文件基础有效性门禁（超过配置的最小体积门禁，非校验/签名/源码包，非不可安装或非桌面包）。
pub fn is_valid_installer_asset(name: &str, size_bytes: u64) -> bool {
    super::context::SizeGate::Strict.allows(size_bytes)
        && ParsedAsset::parse(name, true).is_installer()
}
