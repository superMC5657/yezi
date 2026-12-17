use super::vocab::{
    contains_word, detect_arch, detect_explicit_os, is_bare_binary_platform_token,
    normalize_template_key, strip_asset_extension, tail_has_bare_binary_platform_token,
    DetectedArch, DetectedOs, OsConfidence,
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

/// 判断文件名是否为排除的校验和、签名或轻量元数据文件。
pub fn is_excluded_signature_or_text(name_lower: &str) -> bool {
    const EXCLUDED_SUFFIXES: &[&str] = &[
        ".sha256",
        ".sha512",
        ".sha1",
        ".md5",
        ".sig",
        ".asc",
        ".txt",
        ".md",
        ".json",
        ".yml",
        ".yaml",
        ".xml",
        ".sbom",
        ".blockmap",
        ".zsync",
    ];
    if EXCLUDED_SUFFIXES.iter().any(|s| name_lower.ends_with(s)) {
        return true;
    }
    name_lower.contains("checksum")
        || name_lower.contains("sha256sum")
        || name_lower.contains("sha512sum")
        || name_lower.contains("md5sum")
}

/// 判断文件名是否为 macOS `.app` 打包的 tar 归档（属于二进制分发包，非源码包）。
pub fn is_app_bundle_tarball(name_lower: &str) -> bool {
    name_lower.ends_with(".app.tar.gz")
        || name_lower.ends_with(".app.tgz")
        || name_lower.ends_with(".app.tar.xz")
        || name_lower.ends_with(".app.tar")
}

pub(crate) fn is_manual_archive(lower: &str) -> bool {
    [".7z", ".rar", ".tar.bz2"]
        .iter()
        .any(|ext| lower.ends_with(ext))
        && !["debug", "symbols", "debuginfo", "dsym", "pdb", "src"]
            .iter()
            .any(|word| super::vocab::contains_word(lower, word))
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

/// 判断是否为源码包（源码归档或含源码标记的包，不可作为安装包）。
pub fn is_source_package(name_lower: &str) -> bool {
    if has_explicit_source_marker(name_lower) {
        return true;
    }
    if is_tar_archive(name_lower) {
        if is_app_bundle_tarball(name_lower) {
            return false;
        }
        let has_desktop_os = detect_explicit_os(name_lower).is_some_and(|os| os.is_desktop());
        let arch = detect_arch(name_lower);
        if has_desktop_os && arch.explicit {
            return false;
        }
        return true;
    }
    false
}

fn detect_unix_os(name_lower: &str) -> Option<DetectedOs> {
    detect_explicit_os(name_lower).filter(|os| matches!(os, DetectedOs::MacOS | DetectedOs::Linux))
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

fn classify_bare_binary(
    name_lower: &str,
    arch: DetectedArch,
) -> Option<(AssetKind, DetectedOs, DetectedArch)> {
    let trimmed = name_lower.trim();
    if trimmed.is_empty() || trimmed.starts_with('.') {
        return None;
    }
    if NON_BINARY_BARE_NAMES
        .iter()
        .any(|doc| contains_word(trimmed, doc))
        || trimmed.contains("checksum")
        || trimmed.contains("sha256")
        || trimmed.contains("sha512")
        || trimmed.contains("sha1")
        || trimmed.contains("md5")
    {
        return None;
    }
    if has_trailing_file_extension(trimmed) || !has_only_platform_suffix(trimmed) {
        return None;
    }
    let os = detect_unix_os(trimmed)?;
    Some((AssetKind::PortableBinary, os, arch))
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
}

/// 判断 Windows `.exe` stem（已剥离 `.exe`）是否携带显式安装向导关键词。
pub fn has_explicit_installer_keyword(stem_lower: &str) -> bool {
    const KEYWORDS: &[&str] = &["setup", "installer", "install", "bootstrapper", "websetup"];
    if KEYWORDS.iter().any(|kw| contains_word(stem_lower, kw)) {
        return true;
    }
    if stem_lower.ends_with(".paf") || stem_lower.contains(".paf.") {
        return true;
    }
    stem_lower
        .split(['-', '_', '.'])
        .any(|seg| seg.ends_with("setup") || seg.ends_with("installer"))
}

/// 阶段 1：对单个资产文件名做纯词法分类与置信度标注。
pub fn classify_single(filename: &str) -> SingleClassification {
    let name_lower = filename.to_lowercase();
    let n = name_lower.as_str();
    let arch_match = detect_arch(n);
    let (stem, _) = strip_asset_extension(n);
    let template_key = normalize_template_key(stem);
    let is_tar = is_tar_archive(n);

    let (kind, is_msix, os, os_confidence, arch, arch_explicit) = if n.ends_with(".msi") {
        (
            AssetKind::Msi,
            false,
            DetectedOs::Windows,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".exe") {
        let is_explicit_portable = !has_explicit_installer_keyword(stem)
            && (stem.ends_with("-portable")
                || stem.ends_with("_portable")
                || stem.ends_with(".portable")
                || contains_word(stem, "portable"));
        let exe_kind = if is_explicit_portable {
            AssetKind::PortableBinary
        } else {
            AssetKind::SetupExe
        };
        (
            exe_kind,
            false,
            DetectedOs::Windows,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".msix") || n.ends_with(".msixbundle") {
        (
            AssetKind::Other,
            true,
            DetectedOs::Windows,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".deb") {
        (
            AssetKind::Deb,
            false,
            DetectedOs::Linux,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".rpm") {
        (
            AssetKind::Rpm,
            false,
            DetectedOs::Linux,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".appimage") {
        (
            AssetKind::AppImage,
            false,
            DetectedOs::Linux,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".dmg") {
        (
            AssetKind::Dmg,
            false,
            DetectedOs::MacOS,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".pkg") {
        (
            AssetKind::Pkg,
            false,
            DetectedOs::MacOS,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".apk") {
        (
            AssetKind::Apk,
            false,
            DetectedOs::Android,
            OsConfidence::Hard,
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".zip") {
        if n.ends_with(".app.zip") {
            (
                AssetKind::PortableZip,
                false,
                DetectedOs::MacOS,
                OsConfidence::Hard,
                arch_match.arch,
                arch_match.explicit,
            )
        } else {
            match detect_explicit_os(n) {
                Some(DetectedOs::NonDesktop) => (
                    AssetKind::Other,
                    false,
                    DetectedOs::NonDesktop,
                    OsConfidence::Explicit,
                    arch_match.arch,
                    arch_match.explicit,
                ),
                Some(explicit_os) => (
                    AssetKind::PortableZip,
                    false,
                    explicit_os,
                    OsConfidence::Explicit,
                    arch_match.arch,
                    arch_match.explicit,
                ),
                None => (
                    AssetKind::PortableZip,
                    false,
                    DetectedOs::Windows,
                    OsConfidence::WeakDefault,
                    arch_match.arch,
                    arch_match.explicit,
                ),
            }
        }
    } else if n.ends_with(".7z") || n.ends_with(".rar") || n.ends_with(".tar.bz2") {
        (
            AssetKind::Other,
            false,
            detect_explicit_os(n).unwrap_or(DetectedOs::Unknown),
            if detect_explicit_os(n).is_some() {
                OsConfidence::Explicit
            } else {
                OsConfidence::None
            },
            arch_match.arch,
            arch_match.explicit,
        )
    } else if n.ends_with(".spk")
        || n.ends_with(".fpk")
        || n.ends_with(".flatpak")
        || n.ends_with(".pacman")
    {
        (
            AssetKind::Other,
            false,
            DetectedOs::NonDesktop,
            OsConfidence::Explicit,
            DetectedArch::Universal,
            false,
        )
    } else if n.ends_with(".tar.gz")
        || n.ends_with(".tar.xz")
        || n.ends_with(".tgz")
        || n.ends_with(".tar")
    {
        if is_app_bundle_tarball(n) {
            (
                AssetKind::PortableTarball,
                false,
                DetectedOs::MacOS,
                OsConfidence::Hard,
                arch_match.arch,
                arch_match.explicit,
            )
        } else {
            match detect_explicit_os(n) {
                Some(DetectedOs::NonDesktop) => (
                    AssetKind::Other,
                    false,
                    DetectedOs::NonDesktop,
                    OsConfidence::Explicit,
                    arch_match.arch,
                    arch_match.explicit,
                ),
                Some(explicit_os) => (
                    AssetKind::PortableTarball,
                    false,
                    explicit_os,
                    OsConfidence::Explicit,
                    arch_match.arch,
                    arch_match.explicit,
                ),
                None => (
                    AssetKind::PortableTarball,
                    false,
                    DetectedOs::Linux,
                    OsConfidence::WeakDefault,
                    arch_match.arch,
                    arch_match.explicit,
                ),
            }
        }
    } else if let Some((bare_kind, bare_os, bare_arch)) = classify_bare_binary(n, arch_match.arch) {
        (
            bare_kind,
            false,
            bare_os,
            OsConfidence::Explicit,
            bare_arch,
            arch_match.explicit,
        )
    } else {
        (
            AssetKind::Other,
            false,
            DetectedOs::Unknown,
            OsConfidence::None,
            DetectedArch::Universal,
            false,
        )
    };

    SingleClassification {
        kind,
        is_msix,
        os,
        os_confidence,
        arch,
        arch_explicit,
        stem_lower: stem.to_string(),
        template_key,
        is_tar_archive: is_tar,
    }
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
    if !super::context::SizeGate::Strict.allows(size_bytes) {
        return false;
    }
    let lower = name.to_lowercase();
    if is_excluded_signature_or_text(&lower) {
        return false;
    }
    if is_source_package(&lower) {
        return false;
    }
    let c = classify_single(name);
    c.is_supported_desktop_or_mobile_installer()
}
