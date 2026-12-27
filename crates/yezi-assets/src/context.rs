use super::exe::{paired_stem, ExeRole};
use super::single::{Admission, ParsedAsset, SingleClassification};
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

/// 同版证据只在一次 Release 分析中有效。
#[derive(Default)]
struct ReleaseEvidence {
    anchors: HashMap<DetectedOs, PlatformEvidence>,
    explicit_archives: HashSet<(DetectedOs, &'static str)>,
    blockmaps: HashSet<String>,
    cached_mac_zips: HashSet<String>,
    mac_manifest: bool,
    paired_exes: HashSet<String>,
    unix_binaries: HashSet<String>,
}

#[derive(Default)]
struct PlatformEvidence {
    stems: HashSet<String>,
    templates: HashSet<String>,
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

impl ReleaseEvidence {
    fn observe(&mut self, item: &ParsedAsset, cached_mac_zip: bool) {
        // 更新元数据即使很小也可辅助辨别 ZIP 的平台，但不能成为安装对象。
        self.mac_manifest |= is_mac_updater_manifest(&item.lower);
        if let Some(target) = item.lower.strip_suffix(".blockmap") {
            self.blockmaps.insert(target.to_owned());
        }
        if !item.is_installer() {
            return;
        }
        let cls = &item.classification;
        if cached_mac_zip && cls.os_confidence == OsConfidence::WeakDefault {
            self.cached_mac_zips.insert(item.lower.clone());
        }
        if cls.os_confidence == OsConfidence::Hard && cls.os.is_desktop() {
            let anchor = self.anchors.entry(cls.os).or_default();
            anchor.stems.insert(cls.stem_lower.clone());
            anchor.templates.insert(cls.template_key.clone());
        }
        if cls.os.is_desktop()
            && matches!(
                cls.os_confidence,
                OsConfidence::Hard | OsConfidence::Explicit
            )
            && matches!(
                cls.kind,
                AssetKind::PortableZip | AssetKind::PortableTarball
            )
        {
            self.explicit_archives.insert((cls.os, cls.kind.as_str()));
        }
        if item.exe == Some(ExeRole::Installer) {
            if let Some(base) = paired_stem(&cls.stem_lower) {
                self.paired_exes.insert(base);
            }
        }
        if cls.kind == AssetKind::PortableBinary
            && matches!(cls.os, DetectedOs::Linux | DetectedOs::MacOS)
        {
            self.unix_binaries
                .insert(strip_os_tokens_from_template(&cls.template_key));
        }
    }

    fn archive_score(&self, cls: &SingleClassification, name: &str, target: DetectedOs) -> i32 {
        let zip = cls.kind == AssetKind::PortableZip;
        let mut score = if target == cls.os { 10 } else { 0 };
        if let Some(anchor) = self.anchors.get(&target) {
            // ZIP 更常和 Windows/macOS 原生包同发，tar 则更常和 Linux 包同发。
            let preferred = zip != (target == DetectedOs::Linux);
            if anchor.stems.contains(&cls.stem_lower) {
                score += if preferred { 50 } else { 20 };
            }
            if anchor.templates.contains(&cls.template_key) {
                score += if preferred { 25 } else { 10 };
            }
        }
        // 只有未标注平台的 ZIP 需要此线索，且同名原生包和 macOS 更新清单优先。
        if zip && target == DetectedOs::Windows && self.paired_exes.contains(&cls.stem_lower) {
            score += 25;
        }
        if zip
            && target == DetectedOs::MacOS
            && ((self.blockmaps.contains(name)
                && (self.mac_manifest || self.anchors.contains_key(&target)))
                // 详情投影会过滤更新元数据。恢复这个 ZIP 的证据，不能影响同版其他文件。
                || self.cached_mac_zips.contains(name))
        {
            score += 80;
        }
        if self
            .explicit_archives
            .contains(&(target, cls.kind.as_str()))
        {
            score -= 40;
        }
        score
    }

    fn resolve(&self, item: &mut ParsedAsset) {
        let cls = &mut item.classification;
        if cls.os_confidence == OsConfidence::WeakDefault {
            let score = |os| self.archive_score(cls, &item.lower, os);
            let resolved = pick_winning_os(
                score(DetectedOs::Windows),
                score(DetectedOs::MacOS),
                score(DetectedOs::Linux),
            );
            if cls.os != resolved {
                cls.os = resolved;
                // Intel、Silicon 等架构标记的含义取决于最终平台。
                let arch = super::vocab::target_arch(&cls.stem_lower, resolved);
                cls.arch = arch.arch;
                cls.arch_explicit = arch.explicit;
            }
        }
        if item.admission == Admission::PendingTar
            && cls.os == DetectedOs::Linux
            && self
                .anchors
                .get(&cls.os)
                .is_some_and(|a| a.stems.contains(&cls.stem_lower))
        {
            item.admission = Admission::Installable;
        }
        // 同平台严格保留版本、架构和变体，跨平台才用去掉 OS 的模板。
        if item.admission == Admission::Installable
            && item.exe == Some(ExeRole::Unmarked)
            && (self.paired_exes.contains(&cls.stem_lower)
                || (!self.unix_binaries.is_empty()
                    && self
                        .unix_binaries
                        .contains(&strip_os_tokens_from_template(&cls.template_key))))
        {
            cls.kind = AssetKind::PortableBinary;
        }
    }
}

/// 先收集完整证据，再逐项裁决，最后仅在同平台、同形态的构建族内补全隐式架构。
pub(crate) fn refine_release_context(
    raw: &[RawAsset<'_>],
    size_gate: SizeGate,
) -> Vec<ParsedAsset> {
    refine(raw.iter().map(|a| (a.name, a.size_bytes, false)), size_gate)
}

/// 旧详情可能缺少可安装归档，或未标注平台的 ZIP 与更新元数据不一致。
/// 仅对这些情况请求本地原始发布正文。
pub fn needs_raw_replay(
    assets: &[ReleaseAsset],
    asset_ids: &std::collections::BTreeMap<String, String>,
) -> bool {
    let weak_zip = assets.iter().any(|a| {
        a.kind == "portable_zip"
            && (a.os == "macos") != asset_ids.contains_key(&format!("{}.blockmap", a.name))
            && super::single::classify_single(&a.name).os_confidence == OsConfidence::WeakDefault
    });
    if weak_zip || asset_ids.len() <= assets.len() {
        return weak_zip;
    }
    let visible: HashSet<_> = assets.iter().map(|a| a.name.as_str()).collect();
    asset_ids.keys().any(|name| {
        !visible.contains(name.as_str())
            && super::single::is_tar_archive(&name.to_ascii_lowercase())
            && ParsedAsset::parse(name, true).is_installer()
    })
}

pub(crate) fn refine_cached_assets(
    assets: &[ReleaseAsset],
    size_gate: SizeGate,
) -> Vec<ParsedAsset> {
    refine(
        assets.iter().map(|asset| {
            (
                asset.name.as_str(),
                asset.size_bytes,
                asset.kind == "portable_zip" && asset.os == "macos",
            )
        }),
        size_gate,
    )
}

fn refine<'a>(
    raw: impl Iterator<Item = (&'a str, u64, bool)>,
    size_gate: SizeGate,
) -> Vec<ParsedAsset> {
    let mut evidence = ReleaseEvidence::default();
    let min_bytes = installer_min_size_bytes();
    let mut items: Vec<_> = raw
        .map(|(name, bytes, cached_mac_zip)| {
            let item = ParsedAsset::parse(name, size_gate.allows_with_min(bytes, min_bytes));
            evidence.observe(&item, cached_mac_zip);
            item
        })
        .collect();
    for item in &mut items {
        evidence.resolve(item);
    }
    infer_implicit_architectures(&mut items);
    items
}

fn infer_implicit_architectures(items: &mut [ParsedAsset]) {
    let mut groups: HashMap<(DetectedOs, &'static str, String), Vec<usize>> = HashMap::new();
    for (idx, item) in items.iter().enumerate() {
        if !item.is_installer() || !item.classification.os.is_desktop() {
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
