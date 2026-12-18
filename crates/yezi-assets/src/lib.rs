pub mod checksum;
pub mod context;
pub mod deb_variant;
#[cfg(test)]
mod eval_tests;
pub mod rank;
pub mod single;
pub mod vocab;

pub use checksum::{
    checksum_asset_platform_eligible, checksum_asset_platform_eligible_for,
    checksum_asset_platform_eligible_for_host, is_checksum_manifest_asset,
};
pub use context::{size_gate_for_app, size_gate_for_forge, RawAsset, SizeGate};
pub use rank::{
    current_target_arch, current_target_os, mark_recommended_asset,
    mark_recommended_asset_for_host, score_asset, score_asset_for_host, score_asset_for_repo,
    score_asset_for_repo_and_host, select_best_asset, select_best_asset_for_repo,
    select_best_asset_for_repo_and_host, sort_assets_for_host, TargetHost,
    PENALTY_ASSET_ALT_VARIANT, PENALTY_ASSET_ARCH_MISMATCH, PENALTY_ASSET_COMPANION,
    PENALTY_ASSET_OS_MISMATCH, SCORE_ASSET_ARCH_COMPAT_X86, SCORE_ASSET_ARCH_MATCH,
    SCORE_ASSET_ARCH_UNIVERSAL, SCORE_ASSET_KIND_PORTABLE, SCORE_ASSET_KIND_PORTABLE_BINARY,
    SCORE_ASSET_KIND_PRIMARY, SCORE_ASSET_KIND_SECONDARY, SCORE_ASSET_KIND_TARBALL,
    SCORE_ASSET_KIND_TERTIARY, SCORE_ASSET_NAME_MATCHES_REPO, SCORE_ASSET_OS_ALL,
    SCORE_ASSET_OS_MATCH,
};
pub use single::{
    classify_asset, classify_asset_fields, classify_single, is_app_bundle_tarball,
    is_excluded_signature_or_text, is_source_package, is_valid_installer_asset,
    SingleClassification,
};
pub use vocab::{DetectedArch, DetectedOs};

use yezi_model::models::ReleaseAsset;

pub use context::{
    installer_min_size_bytes, set_installer_min_size_bytes, DEFAULT_INSTALLER_MIN_SIZE_BYTES,
};
use std::collections::{BTreeSet, HashMap};

/// 整份 Release 资产分析输出：已过滤、分类、匹配 SHA-256、按宿主排序并标注 `recommended`，附带推导出的支持平台。
#[derive(Debug, Clone)]
pub struct AnalyzedRelease {
    pub assets: Vec<ReleaseAsset>,
    pub platforms: Vec<String>,
}

/// Filter presentation sidecars only: release analysis still sees all raw assets.
pub fn is_product_display_asset(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    !name.is_empty()
        && ![
            ".sig",
            ".asc",
            ".pem",
            ".gpg",
            ".sign",
            ".signature",
            ".sha256",
            ".sha512",
            ".sha1",
            ".md5",
            ".checksum",
            ".hash",
            ".sbom",
            ".blockmap",
            ".zsync",
            ".json",
            ".yml",
            ".yaml",
            ".txt",
            ".md",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix))
        && ![
            "checksum",
            "checksums",
            "sha256sums",
            "sha512sums",
            "md5sums",
        ]
        .iter()
        .any(|hint| name.contains(hint))
}

/// 平台排序 SSOT（deduce 结果统一经此排序）。
pub fn sort_platforms(platforms: &mut [String]) {
    const ORDER: &[&str] = &["windows", "macos", "linux", "ios", "android"];
    platforms.sort_by_key(|p| ORDER.iter().position(|&x| x == p.as_str()).unwrap_or(99));
}

fn collect_platforms<'a>(entries: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let mut set = BTreeSet::new();
    for (os, name) in entries {
        if os != "all" && os != "other" && !os.is_empty() {
            set.insert(os.to_string());
        } else {
            let lower = name.to_lowercase();
            if crate::vocab::is_windows_app_package(&lower) {
                set.insert("windows".to_string());
            }
        }
    }
    let mut plats: Vec<String> = set.into_iter().collect();
    sort_platforms(&mut plats);
    plats
}

/// 单入口分析完整原始 Release 资产集合（先用全量文件做上下文消歧，再按有效安装包门禁过滤、回填哈希与宿主打分排序）。
pub fn analyze_release(
    raw: &[RawAsset<'_>],
    checksums: &HashMap<String, String>,
    repo: &str,
    host: TargetHost,
    size_gate: SizeGate,
) -> AnalyzedRelease {
    let refined = context::refine_release_context(raw, size_gate);
    let mut assets = Vec::new();

    for (raw_item, ctx) in raw.iter().zip(refined) {
        if !ctx.is_valid_installer && !ctx.is_download_only {
            continue;
        }
        let (kind, os, arch) = ctx.classification.to_fields();
        let sha256 = checksums.get(raw_item.name).cloned();
        assets.push(ReleaseAsset {
            upstream_id: raw_item
                .upstream_id
                .filter(|id| *id > 0)
                .map(|id| id.to_string()),
            name: raw_item.name.to_string(),
            download_url: raw_item.download_url.to_string(),
            size_bytes: raw_item.size_bytes,
            sha256,
            os,
            arch,
            kind,
            recommended: false,
            actions: None,
        });
    }

    rank::sort_assets_for_host(&mut assets, repo, host);
    let platforms = collect_platforms(
        assets
            .iter()
            .filter(|a| a.kind != "other")
            .map(|a| (a.os.as_str(), a.name.as_str())),
    );
    AnalyzedRelease { assets, platforms }
}

fn platforms_and_count_from_raw(raw: &[RawAsset<'_>], size_gate: SizeGate) -> (Vec<String>, usize) {
    let refined = context::refine_release_context(raw, size_gate);
    let mut pairs: Vec<(String, &str)> = Vec::new();
    let mut valid_count = 0usize;
    for (raw_item, ctx) in raw.iter().zip(refined) {
        if !ctx.is_valid_installer {
            continue;
        }
        valid_count += 1;
        let (_, os, _) = ctx.classification.to_fields();
        pairs.push((os, raw_item.name));
    }
    let platforms = collect_platforms(pairs.iter().map(|(os, name)| (os.as_str(), *name)));
    (platforms, valid_count)
}

/// 从完整原始资产切片推导支持的平台列表（带集合上下文消歧与体积门禁）。
pub fn platforms_from_raw_assets(raw: &[RawAsset<'_>], size_gate: SizeGate) -> Vec<String> {
    platforms_and_count_from_raw(raw, size_gate).0
}

/// 从已有 `ReleaseAsset` 切片按指定体积门禁推导支持的平台列表与有效资产数（单次上下文推理）。
pub fn platforms_and_valid_count(
    assets: &[ReleaseAsset],
    size_gate: SizeGate,
) -> (Vec<String>, usize) {
    let raw = RawAsset::from_release_assets(assets);
    platforms_and_count_from_raw(&raw, size_gate)
}

/// 从已有 `ReleaseAsset` 切片按指定体积门禁推导支持的平台列表。
pub fn platforms_from_assets_with_gate(
    assets: &[ReleaseAsset],
    size_gate: SizeGate,
) -> Vec<String> {
    let raw = RawAsset::from_release_assets(assets);
    platforms_from_raw_assets(&raw, size_gate)
}

/// 对一组原始/未过滤 `ReleaseAsset` 执行原地分类刷新（不过滤条目，用于多源 provider 解析与缓存刷新）。
pub fn refresh_assets_classification(assets: &mut [ReleaseAsset]) {
    let raw = RawAsset::from_release_assets(assets);
    // 刷新纯分类时不因 size==0 丢弃上下文信号，允许未知零大小参与聚类
    let refined = context::refine_release_context(&raw, SizeGate::AllowUnknownZero);
    for (asset, ctx) in assets.iter_mut().zip(refined) {
        let (kind, os, arch) = ctx.classification.to_fields();
        asset.kind = kind;
        asset.os = os;
        asset.arch = arch;
    }
}

/// 对已落盘/多源 `ReleaseAsset` 执行统一自愈：上下文重分类、过滤无效包、按宿主降序排列并标注 `recommended`，
/// 同时返回基于本次 Stage 2 上下文推导出的平台列表（保留 `.blockmap`/`.yml` 消歧结果）。
pub fn heal_release_assets_with_gate(
    releases: &mut Vec<ReleaseAsset>,
    repo: &str,
    host: TargetHost,
    size_gate: SizeGate,
) -> Vec<String> {
    let raw = RawAsset::from_release_assets(releases);
    let refined = context::refine_release_context(&raw, size_gate);

    let old = std::mem::take(releases);
    for (mut asset, ctx) in old.into_iter().zip(refined) {
        if !ctx.is_valid_installer && !ctx.is_download_only {
            continue;
        }
        let (kind, os, arch) = ctx.classification.to_fields();
        asset.kind = kind;
        asset.os = os;
        asset.arch = arch;
        asset.recommended = false;
        releases.push(asset);
    }

    rank::sort_assets_for_host(releases, repo, host);
    collect_platforms(
        releases
            .iter()
            .filter(|a| a.kind != "other")
            .map(|a| (a.os.as_str(), a.name.as_str())),
    )
}
