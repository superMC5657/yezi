use super::single::{
    classify_single, has_explicit_source_marker, is_excluded_signature_or_text, is_source_package,
    SingleClassification,
};
use super::vocab::{DetectedArch, DetectedOs, OsConfidence};
use std::collections::{HashMap, HashSet};
use yezi_model::coord::{ForgeType, RepositoryUrlParser};
use yezi_model::models::ReleaseAsset;
pub use yezi_model::runtime_policy::{
    installer_min_size_bytes, set_installer_min_size_bytes, DEFAULT_INSTALLER_MIN_SIZE_BYTES,
};
use yezi_model::{AssetKind, GitHubAssetResponse};

/// 原始 Release 资产输入（未过滤的完整列表，保留 `.blockmap`/`.yml`/`.sig` 供 Stage 2 推理使用）。
#[derive(Debug, Clone, Copy)]
pub struct RawAsset<'a> {
    pub upstream_id: Option<u64>,
    pub name: &'a str,
    pub download_url: &'a str,
    pub size_bytes: u64,
}

impl<'a> RawAsset<'a> {
    pub fn from_release_asset(asset: &'a ReleaseAsset) -> Self {
        Self {
            upstream_id: asset.upstream_id.as_deref().and_then(|id| id.parse().ok()),
            name: asset.name.as_str(),
            download_url: asset.download_url.as_str(),
            size_bytes: asset.size_bytes,
        }
    }

    pub fn from_release_assets(assets: &'a [ReleaseAsset]) -> Vec<Self> {
        assets.iter().map(Self::from_release_asset).collect()
    }

    pub fn from_github_asset(asset: &'a GitHubAssetResponse) -> Self {
        Self {
            upstream_id: asset.id,
            name: asset.name.as_str(),
            download_url: asset.browser_download_url.as_str(),
            size_bytes: asset.size,
        }
    }

    pub fn from_github_assets(assets: &'a [GitHubAssetResponse]) -> Vec<Self> {
        assets.iter().map(Self::from_github_asset).collect()
    }
}

/// 资产大小门禁模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeGate {
    /// 严格模式（GitHub / Gitea / 缓存自愈）：必须严格大于配置的最小体积门禁（默认 500 KB）。
    Strict,
    /// 允许 `size == 0`（GitLab Release Links API 不返回体积），仍拒绝 `1..=min_bytes` 占位包。
    AllowUnknownZero,
}

impl SizeGate {
    pub(crate) fn allows(self, size_bytes: u64) -> bool {
        self.allows_with_min(size_bytes, installer_min_size_bytes())
    }

    pub(crate) fn allows_with_min(self, size_bytes: u64, min_bytes: u64) -> bool {
        match self {
            SizeGate::Strict => size_bytes > min_bytes,
            SizeGate::AllowUnknownZero => size_bytes == 0 || size_bytes > min_bytes,
        }
    }
}

/// 按代码托管源选择资产体积门禁（GitLab Release Links 不返回字节大小）。
pub fn size_gate_for_forge(forge: ForgeType) -> SizeGate {
    if forge == ForgeType::GitLab {
        SizeGate::AllowUnknownZero
    } else {
        SizeGate::Strict
    }
}

/// 按应用标识或 `forge` 字段选择资产体积门禁。
pub fn size_gate_for_app(app_id: &str, forge: Option<&str>) -> SizeGate {
    if forge.is_some_and(|f| f.trim().eq_ignore_ascii_case("gitlab")) {
        return SizeGate::AllowUnknownZero;
    }
    if let Some(coord) = RepositoryUrlParser::parse(app_id) {
        return size_gate_for_forge(coord.forge);
    }
    SizeGate::Strict
}

/// 经过 Stage 1 + Stage 2 集合上下文推理后的单资产状态。
#[derive(Debug, Clone)]
pub(crate) struct ContextualAsset {
    pub classification: SingleClassification,
    pub is_valid_installer: bool,
    pub is_download_only: bool,
}

fn strip_os_tokens_from_template(template_key: &str) -> String {
    let kept: Vec<&str> = template_key
        .split('-')
        .filter(|tok| {
            !tok.is_empty()
                && !super::vocab::WINDOWS_OS_TOKENS.contains(tok)
                && !super::vocab::MACOS_OS_TOKENS.contains(tok)
                && !super::vocab::LINUX_OS_TOKENS.contains(tok)
        })
        .collect();
    if kept.is_empty() {
        template_key.to_string()
    } else {
        kept.join("-")
    }
}

fn is_mac_updater_manifest(name_lower: &str) -> bool {
    name_lower == "latest-mac.yml"
        || name_lower == "beta-mac.yml"
        || name_lower == "alpha-mac.yml"
        || (name_lower.starts_with("latest-mac-") && name_lower.ends_with(".yml"))
}

/// 阶段 2：基于完整原始 Release 资产列表的集合上下文推理。
/// 1. 收集 `.blockmap` / `*-mac.yml` 与硬锚点（`.dmg`/`.exe`/`.AppImage` 等）的 stem/template；
/// 2. 对无 OS 标记的 `.zip`/`.tar.*` 做多证据打分与对比排他，消除诸如 `Motrix-2.5.2-x64.zip` 误归 Windows 的错误；
/// 3. 对无 `source`/`src` 标记但与同 Release 硬锚点同 stem 的 `.tar.*`（如 `obsidian-1.15.1.tar.gz`）解除源码误杀；
/// 4. 同 `(os, kind, template)` 族存在 `aarch64` 等显式架构包而缺少 `x86_64` 包时，将未标注架构的主包推导为 `x86_64`。
pub(crate) fn refine_release_context(
    raw: &[RawAsset<'_>],
    size_gate: SizeGate,
) -> Vec<ContextualAsset> {
    let mut items: Vec<ContextualAsset> = Vec::with_capacity(raw.len());
    let mut name_lowers: Vec<String> = Vec::with_capacity(raw.len());

    let mut has_mac_update_yml = false;
    let mut blockmap_targets: HashSet<String> = HashSet::new();

    let mut mac_hard_stems: HashSet<String> = HashSet::new();
    let mut win_hard_stems: HashSet<String> = HashSet::new();
    let mut linux_hard_stems: HashSet<String> = HashSet::new();

    let mut mac_hard_templates: HashSet<String> = HashSet::new();
    let mut win_hard_templates: HashSet<String> = HashSet::new();
    let mut linux_hard_templates: HashSet<String> = HashSet::new();

    let mut explicit_zip_oses: HashSet<DetectedOs> = HashSet::new();
    let mut explicit_tar_oses: HashSet<DetectedOs> = HashSet::new();

    for r in raw {
        let lower = r.name.to_lowercase();
        if is_mac_updater_manifest(&lower) {
            has_mac_update_yml = true;
        }
        if let Some(target) = lower.strip_suffix(".blockmap") {
            blockmap_targets.insert(target.to_string());
        }

        let cls = classify_single(r.name);
        let size_ok = size_gate.allows(r.size_bytes);
        let not_excluded = !is_excluded_signature_or_text(&lower);
        let not_source = !is_source_package(&lower);
        let is_valid =
            size_ok && not_excluded && not_source && cls.is_supported_desktop_or_mobile_installer();

        if size_ok && not_excluded && cls.os_confidence == OsConfidence::Hard {
            match cls.os {
                DetectedOs::MacOS => {
                    mac_hard_stems.insert(cls.stem_lower.clone());
                    mac_hard_templates.insert(cls.template_key.clone());
                }
                DetectedOs::Windows => {
                    win_hard_stems.insert(cls.stem_lower.clone());
                    win_hard_templates.insert(cls.template_key.clone());
                }
                DetectedOs::Linux => {
                    linux_hard_stems.insert(cls.stem_lower.clone());
                    linux_hard_templates.insert(cls.template_key.clone());
                }
                _ => {}
            }
        }

        if size_ok
            && not_excluded
            && matches!(
                cls.os_confidence,
                OsConfidence::Hard | OsConfidence::Explicit
            )
            && cls.os.is_desktop()
        {
            if cls.kind == AssetKind::PortableZip {
                explicit_zip_oses.insert(cls.os);
            } else if cls.kind == AssetKind::PortableTarball {
                explicit_tar_oses.insert(cls.os);
            }
        }

        // Keep only known distribution archives for manual downloads. Signatures,
        // source tarballs, symbols and metadata do not become storefront items.
        let is_download_only =
            super::single::is_manual_archive(&lower) && size_ok && not_excluded && not_source;
        name_lowers.push(lower);
        items.push(ContextualAsset {
            classification: cls,
            is_valid_installer: is_valid,
            is_download_only,
        });
    }

    // Pass A: 多证据消除 `WeakDefault` 归档（`.zip` / `.tar.*`）的平台歧义
    for (idx, item) in items.iter_mut().enumerate() {
        let cls = &mut item.classification;
        if cls.os_confidence != OsConfidence::WeakDefault {
            continue;
        }

        if cls.kind == AssetKind::PortableZip {
            let mut win_score: i32 = 10;
            let mut mac_score: i32 = 0;
            let mut lin_score: i32 = 0;

            if blockmap_targets.contains(&name_lowers[idx])
                && (has_mac_update_yml || !mac_hard_stems.is_empty())
            {
                mac_score += 80;
            }
            if mac_hard_stems.contains(&cls.stem_lower) {
                mac_score += 50;
            }
            if win_hard_stems.contains(&cls.stem_lower) {
                win_score += 50;
            }
            if linux_hard_stems.contains(&cls.stem_lower) {
                // Linux 通常以 .tar.* 分发；与 .dmg 并存时，bare .zip 远更偏向 macOS 伴生包
                lin_score += 20;
            }
            if mac_hard_templates.contains(&cls.template_key) {
                mac_score += 25;
            }
            if win_hard_templates.contains(&cls.template_key) {
                win_score += 25;
            }
            if linux_hard_templates.contains(&cls.template_key) {
                lin_score += 10;
            }

            if explicit_zip_oses.contains(&DetectedOs::Windows) {
                win_score -= 40;
            }
            if explicit_zip_oses.contains(&DetectedOs::MacOS) {
                mac_score -= 40;
            }
            if explicit_zip_oses.contains(&DetectedOs::Linux) {
                lin_score -= 40;
            }

            cls.os = pick_winning_os(win_score, mac_score, lin_score);
        } else if cls.kind == AssetKind::PortableTarball {
            let mut win_score: i32 = 0;
            let mut mac_score: i32 = 0;
            let mut lin_score: i32 = 10;

            if linux_hard_stems.contains(&cls.stem_lower) {
                lin_score += 50;
            }
            if mac_hard_stems.contains(&cls.stem_lower) {
                mac_score += 20;
            }
            if win_hard_stems.contains(&cls.stem_lower) {
                win_score += 20;
            }
            if linux_hard_templates.contains(&cls.template_key) {
                lin_score += 25;
            }
            if mac_hard_templates.contains(&cls.template_key) {
                mac_score += 10;
            }
            if win_hard_templates.contains(&cls.template_key) {
                win_score += 10;
            }

            if explicit_tar_oses.contains(&DetectedOs::Linux) {
                lin_score -= 40;
            }
            if explicit_tar_oses.contains(&DetectedOs::MacOS) {
                mac_score -= 40;
            }
            if explicit_tar_oses.contains(&DetectedOs::Windows) {
                win_score -= 40;
            }

            cls.os = pick_winning_os(win_score, mac_score, lin_score);
        }
    }

    // Pass B: 若无源码标记的 `.tar.*` 已被 Pass A/Stage 1 归类为 Linux 且与同 Release Linux 硬锚点共享精确 stem
    // （如 `obsidian-1.15.1.tar.gz` 与 `Obsidian-1.15.1.AppImage`），则提升为有效二进制分发包；
    // 仅匹配 macOS/Windows 硬锚点或平台平局 (`Unknown`) 的 tarball 保持源码包拒绝。
    for (idx, item) in items.iter_mut().enumerate() {
        if item.is_valid_installer {
            continue;
        }
        let lower = &name_lowers[idx];
        if !size_gate.allows(raw[idx].size_bytes) || is_excluded_signature_or_text(lower) {
            continue;
        }
        if has_explicit_source_marker(lower) {
            continue;
        }
        let cls = &item.classification;
        if cls.kind == AssetKind::PortableTarball
            && cls.os == DetectedOs::Linux
            && linux_hard_stems.contains(&cls.stem_lower)
        {
            item.is_valid_installer = true;
        }
    }

    // Pass B2: 若同 Release 存在有效 Unix `PortableBinary`（linux / macos），且同族 Windows `.exe`
    // 不含安装器关键词（如 `jbgit-windows-amd64.exe` 与 `jbgit-linux-amd64` / `jbgit-darwin-arm64`），
    // 提升为 `AssetKind::PortableBinary`（Windows 单文件便携二进制）。
    let unix_portable_templates: HashSet<String> = items
        .iter()
        .filter(|item| {
            item.is_valid_installer
                && item.classification.kind == AssetKind::PortableBinary
                && matches!(
                    item.classification.os,
                    DetectedOs::Linux | DetectedOs::MacOS
                )
        })
        .map(|item| strip_os_tokens_from_template(&item.classification.template_key))
        .collect();
    if !unix_portable_templates.is_empty() {
        for (idx, item) in items.iter_mut().enumerate() {
            if !item.is_valid_installer || !name_lowers[idx].ends_with(".exe") {
                continue;
            }
            let cls = &mut item.classification;
            if cls.kind == AssetKind::SetupExe
                && cls.os == DetectedOs::Windows
                && !super::single::has_explicit_installer_keyword(&cls.stem_lower)
                && unix_portable_templates
                    .contains(&strip_os_tokens_from_template(&cls.template_key))
            {
                cls.kind = AssetKind::PortableBinary;
            }
        }
    }

    // Pass C: 隐式主架构补全（同 OS + Kind + 模板下已有 `aarch64` 等显式架构包而无 `x86_64` 包时，
    // 未显式写架构词的包如 `Motrix-Setup-2.5.2.exe`、`Obsidian-1.15.1.AppImage`、`yt-dlp.exe` 视为 `x86_64`）。
    let mut groups: HashMap<(DetectedOs, &'static str, String), Vec<usize>> = HashMap::new();
    for (idx, item) in items.iter().enumerate() {
        if !item.is_valid_installer || !item.classification.os.is_desktop() {
            continue;
        }
        let key = (
            item.classification.os,
            item.classification.kind.as_str(),
            item.classification.template_key.clone(),
        );
        groups.entry(key).or_default().push(idx);
    }

    for indices in groups.values() {
        if indices.len() < 2 {
            continue;
        }
        let has_explicit_x64 = indices.iter().any(|&i| {
            items[i].classification.arch_explicit
                && items[i].classification.arch == DetectedArch::X86_64
        });
        if has_explicit_x64 {
            continue;
        }
        let has_other_explicit_arch = indices.iter().any(|&i| {
            items[i].classification.arch_explicit
                && matches!(
                    items[i].classification.arch,
                    DetectedArch::Aarch64
                        | DetectedArch::Armv7
                        | DetectedArch::Armv6
                        | DetectedArch::X86
                )
        });
        if !has_other_explicit_arch {
            continue;
        }
        for &i in indices {
            if !items[i].classification.arch_explicit
                && items[i].classification.arch == DetectedArch::Universal
            {
                items[i].classification.arch = DetectedArch::X86_64;
            }
        }
    }

    items
}

fn pick_winning_os(win_score: i32, mac_score: i32, lin_score: i32) -> DetectedOs {
    let candidates = [
        (DetectedOs::Windows, win_score),
        (DetectedOs::MacOS, mac_score),
        (DetectedOs::Linux, lin_score),
    ];
    let Some(&(best_os, best_score)) = candidates.iter().max_by_key(|(_, s)| *s) else {
        return DetectedOs::Unknown;
    };
    if best_score <= 0 {
        return DetectedOs::Unknown;
    }
    let tied = candidates.iter().filter(|(_, s)| *s == best_score).count();
    if tied > 1 {
        return DetectedOs::Unknown;
    }
    best_os
}
