mod checksum;
pub use checksum::file_checksum;
#[cfg(test)]
mod tests;

use crate::github::developer_profile::EtagGetOutcome;
use crate::github::models::{
    is_placeholder_description, CatalogItem, GitHubAssetResponse, GitHubRepoResponse,
};
use crate::github::CatalogService;
use crate::models::{AppCore, AppDetail};
use crate::repositories::EtagWrite;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT};
use std::collections::HashMap;
use yezi_model::FetchFailure;

use checksum::fetch_checksum_table;
#[cfg(test)]
pub(crate) use checksum::{
    extract_checksums_map, parse_checksum_manifest, CHECKSUM_FETCH_TIMEOUT, MAX_CHECKSUM_BYTES,
};
pub(crate) use checksum::{fill_release_checksums, should_skip_checksum_fetch};
#[cfg(test)]
pub(crate) use yezi_model::homepage::{is_same_repo_homepage, normalize_http_homepage};
pub use yezi_model::homepage::{lowercase_http_scheme, resolve_homepage};

/// 预读的 ETag 条件请求缓存束（由调用方短锁预读传入，彻底消除底层 DB 直连）。
#[derive(Debug, Clone, Default)]
pub struct DetailEtagPrefetch {
    pub(crate) require_release_status: bool,
    pub(crate) tracked_asset: Option<String>,
    pub release_etag: Option<String>,
    pub release_payload: Option<String>,
    pub projected_release_etag: Option<String>,
    pub(crate) projected_checksum_host: Option<String>,
    pub repo_etag: Option<String>,
    pub repo_payload: Option<String>,
    pub readme_etag: Option<String>,
    pub readme_payload: Option<String>,
    pub(crate) iconless: bool,
}

/// 详情抓取输出：组装后的 `AppDetail` + 待落盘 ETag 列表 + 图标解析 + 诊断信息。
#[derive(Debug, Clone)]
pub struct DetailFetchOutput {
    pub detail: AppDetail,
    pub etag_writes: Vec<EtagWrite>,
    pub release_cache_written: bool,
    pub(crate) release_without_validator: bool,
    pub(crate) confirmed_release: Option<crate::db::release_evidence::ReleaseEvidence>,
    pub icon_resolution: Option<crate::icons::DetailIconResolution>,
    pub diag: DetailFetchDiag,
}

fn parse_repo_payload(payload: Option<&String>) -> Option<GitHubRepoResponse> {
    payload.and_then(|pl| serde_json::from_str::<GitHubRepoResponse>(pl).ok())
}

/// 从 SQLite ETag 缓存同步读取 repo 描述（不触网）；已收录仓库应由调用方优先保留人工精校描述。
pub(crate) fn repo_real_description_from_etag(
    db: &crate::db::Database,
    owner: &str,
    repo: &str,
) -> Option<String> {
    let owner = owner.trim();
    let repo = repo.trim();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    let raw = crate::github::github_repo_endpoint(owner, repo);
    let lowered = crate::github::github_repo_endpoint(&owner.to_lowercase(), &repo.to_lowercase());
    let mut urls = vec![raw];
    if !urls.contains(&lowered) {
        urls.push(lowered);
    }
    for url in urls {
        let payload = match db.get_cached_payload(&url) {
            Ok(Some(p)) => p,
            _ => continue,
        };
        if let Some(real) = real_description_from_payload(&payload) {
            return Some(real);
        }
    }
    None
}

pub(crate) fn real_description_from_payload(payload: &str) -> Option<String> {
    let doc: serde_json::Value = serde_json::from_str(payload).ok()?;
    let description = doc.get("description")?.as_str()?.trim();
    (!description.is_empty() && !is_placeholder_description(description))
        .then(|| description.to_owned())
}

/// 详情页内部解析的仓库基础信息与收录项。
struct DetailIdentity {
    owner: String,
    repo: String,
    name: String,
    desc: String,
    icon: String,
    icon_bg: String,
    catalog_item: Option<CatalogItem>,
}

/// 身份解析 seam：取出仓库坐标、基础元数据与可选收录项。
fn resolve_detail_identity(svc: &CatalogService, id: &str) -> Result<DetailIdentity, String> {
    let coords = svc.get_repo_coordinates(id)?;
    let catalog_item = svc.get_catalog_item(id);
    Ok(DetailIdentity {
        owner: coords.owner,
        repo: coords.repo,
        name: coords.name,
        desc: coords.description,
        icon: coords.icon,
        icon_bg: coords.icon_bg,
        catalog_item,
    })
}

/// 详情抓取子阶段诊断汇总（供上层宽事件单行输出，底层不直接刷屏）。
#[derive(Debug, Clone, Default)]
pub struct DetailFetchDiag {
    pub steps: Vec<String>,
    pub rate_summary: Option<String>,
    pub checksum_why: Option<String>,
    pub icon_source: Option<String>,
}

/// repo 抓取 seam：ETag 条件请求 + 限流上报 + 缓存回退解析（返回待写 ETag 与 `HttpDiag`）。
async fn fetch_repo_info(
    client: &reqwest::Client,
    api_base: Option<&str>,
    base_headers: &HeaderMap,
    repo_url: &str,
    repo_etag: Option<&str>,
    repo_payload: Option<String>,
    id: &str,
) -> (
    Option<GitHubRepoResponse>,
    Option<EtagWrite>,
    crate::log_support::HttpDiag,
) {
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, base_headers);
    let (outcome, diag) = crate::github::http::get_with_etag_diag(
        client,
        repo_url,
        api_base,
        base_headers,
        repo_etag,
    )
    .await;
    match outcome {
        EtagGetOutcome::Fresh { text, etag } => {
            let etag_write = etag.map(|et| EtagWrite {
                url: repo_url.to_string(),
                etag: et,
                payload: text.clone(),
                timestamp: crate::github::http::now_secs(),
            });
            (
                serde_json::from_str::<GitHubRepoResponse>(&text).ok(),
                etag_write,
                diag,
            )
        }
        other => {
            if matches!(other, EtagGetOutcome::Unauthorized) {
                auth_attempt.check_401(401, &format!("op=detail-repo id={}", id));
            }
            (parse_repo_payload(repo_payload.as_ref()), None, diag)
        }
    }
}

/// `304` 复用命中且远端 `/repos` 返回时刷新动态指标与回退元数据：
/// - `stars` / `forks` 以远端显式数值为准（含合法 `0`）；
/// - `license` 仅在解析值为具体协议，或缓存原协议为空/占位时更新，避免 `OpenSource` 覆盖缓存中的 `MIT` 等具体协议。
fn apply_304_repo_refresh(
    detail: &mut AppDetail,
    repo_info: &GitHubRepoResponse,
    catalog_item: Option<&CatalogItem>,
    owner: &str,
    repo: &str,
) {
    let DetailStats {
        stars,
        forks,
        license,
        homepage,
    } = resolve_detail_stats(Some(repo_info), catalog_item, owner, repo);
    if repo_info.stargazers_count.is_some() {
        detail.core.stars = stars;
    }
    if repo_info.forks_count.is_some() {
        detail.core.forks = forks;
    }
    if CatalogItem::is_concrete_license(&license)
        || !CatalogItem::is_concrete_license(&detail.core.license)
    {
        detail.core.license = license;
    }
    if homepage.is_some() {
        detail.core.homepage = homepage;
    }
    let (eff_desc, eff_en) = resolve_effective_descriptions(
        catalog_item,
        detail.core.description.clone(),
        Some(repo_info),
    );
    detail.core.description = eff_desc;
    if eff_en.is_some() {
        detail.core.description_en = eff_en;
    }
    if let Some(is_priv) = repo_info.private {
        detail.is_private = is_priv;
    }
}

/// Private cache namespace; never requested from the network. The marker and
/// the full detail are written together. Lightweight fetches only own the raw ETag.
pub(crate) fn projection_etag_key(release_endpoint: &str) -> String {
    format!("{release_endpoint}#full-detail-projection")
}

const APK_CHECKSUM_HOST: &str = "v3:android:apk-checksums";

/// Include only facts that can change bounded manifest/sidecar eligibility.
pub(crate) fn checksum_host_stamp(host: yezi_assets::TargetHost) -> String {
    use yezi_assets::DetectedArch;
    if host.os == yezi_assets::DetectedOs::Android {
        return APK_CHECKSUM_HOST.into();
    }
    format!(
        "v1:{}:{}:{}:{}",
        host.os.as_str(),
        host.arch.as_str(),
        u8::from(host.supports_guest(DetectedArch::X86)),
        u8::from(host.supports_guest(DetectedArch::X86_64))
    )
}

pub(crate) fn permits_cached_checksum_host(
    raw: &crate::github::models::GitHubReleaseResponse,
    projected: Option<&str>,
    current: &str,
) -> bool {
    projected == Some(current)
        || !raw.assets.iter().any(|a| {
            crate::release_assets::is_checksum_manifest_asset(&a.name.to_ascii_lowercase())
        })
}

pub(crate) fn permits_cached_projection(
    raw: &crate::github::models::GitHubReleaseResponse,
    actual: Option<&str>,
    projected: Option<&str>,
) -> bool {
    if let Some(projected) = projected {
        return actual == Some(projected);
    }
    // Old rows have no marker. Raw release fields alone can establish equality
    // except when a checksum came from a separate publisher manifest.
    !raw.assets
        .iter()
        .any(|a| crate::release_assets::is_checksum_manifest_asset(&a.name.to_ascii_lowercase()))
}

/// 304 零开销复用 seam：仅当 ETag 缓存载荷的版本与本地完整详情一致（且 releases/readme 非空）时直接复用；
/// 版本漂移（如轻量检查已把 ETag 推进到新版本）时返回 `None`，落入 `decide_detail_release` 用新载荷重建。
fn reuse_304_cached(
    cached_detail: Option<&AppDetail>,
    catalog_item: Option<&CatalogItem>,
    prefetch: &DetailEtagPrefetch,
    checksum_host: &str,
) -> Option<AppDetail> {
    let existing = cached_detail?;
    if checksum_host == APK_CHECKSUM_HOST
        && existing
            .release
            .as_ref()?
            .apk_checksums
            .as_ref()
            .is_none_or(|m| {
                m.values()
                    .any(|value| matches!(value, crate::models::AssetChecksum::Unavailable))
            })
    {
        return None;
    }
    let raw = prefetch.release_payload.as_deref()?;
    let payload: crate::github::models::GitHubReleaseResponse = serde_json::from_str(raw).ok()?;
    let tag = payload.tag_name.trim();
    if tag.is_empty()
        || existing.release.is_none()
        || existing.release.as_ref().and_then(|r| r.id.as_ref())
            != payload
                .node_id
                .as_ref()
                .or(payload.id.map(|id| id.to_string()).as_ref())
        || existing.core.latest_version.trim() != tag
        || existing.releases.is_empty()
        || existing.readme_markdown.trim().is_empty()
    {
        return None;
    }
    if !permits_cached_projection(
        &payload,
        prefetch.release_etag.as_deref(),
        prefetch.projected_release_etag.as_deref(),
    ) || !permits_cached_checksum_host(
        &payload,
        prefetch.projected_checksum_host.as_deref(),
        checksum_host,
    ) {
        return None;
    }
    let mut detail = existing.clone();
    // A 304 confirms the raw attachments. Reuse their metadata when computing
    // the current classification, even if the saved list has the same names.
    detail.releases = matching_projection(existing, &payload, ProjectionMode::Exact)?;
    let record = detail.release.as_mut()?;
    record.asset_count = Some(payload.assets.len());
    record.asset_ids = super::update_releases::rest_asset_ids(&payload.assets).unwrap_or_default();
    super::detail_assets::heal_cached_detail(&mut detail, catalog_item);
    detail.cached_at = Some(crate::github::http::now_secs());
    detail.is_stale = None;
    Some(detail)
}

/// 仓库没有 README 或暂时读不到时的占位正文。
pub(crate) fn placeholder_readme(name: &str, description: &str) -> String {
    format!("# {name}\n\n{description}")
}

/// readme 抓取输入束（多参数成束，避免长参数列在 join 点散开）。
struct ReadmeFetch<'a> {
    client: &'a reqwest::Client,
    api_base: Option<&'a str>,
    url: &'a str,
    headers: &'a HeaderMap,
    etag: Option<&'a str>,
    payload: Option<&'a String>,
    version_changed: bool,
    has_cached_readme: bool,
    cached_readme: Option<&'a String>,
    default_readme: &'a str,
    log_id: &'a str,
}

/// readme 抓取 seam：版本未变 + 有缓存直接复用；否则 ETag 条件请求，返回 `(markdown, etag_write, step_label)`。
async fn fetch_readme_markdown(req: ReadmeFetch<'_>) -> (String, Option<EtagWrite>, String) {
    if !req.version_changed && req.has_cached_readme {
        if let Some(r) = req.cached_readme {
            return (r.clone(), None, "readme:cached".to_string());
        }
    }
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, req.headers);
    let (outcome, diag) = crate::github::http::get_with_etag_diag(
        req.client,
        req.url,
        req.api_base,
        req.headers,
        req.etag,
    )
    .await;
    let step = diag.step_label("readme");
    let mut etag_write: Option<EtagWrite> = None;
    let text = match outcome {
        EtagGetOutcome::Fresh { text, etag } => {
            etag_write = etag.map(|et| EtagWrite {
                url: req.url.to_string(),
                etag: et,
                payload: text.clone(),
                timestamp: crate::github::http::now_secs(),
            });
            if text.is_empty() {
                req.default_readme.to_string()
            } else {
                text
            }
        }
        EtagGetOutcome::NotModified => {
            if let Some(pl) = req.payload {
                if pl.is_empty() {
                    req.default_readme.to_string()
                } else {
                    pl.clone()
                }
            } else if let Some(r) = req.cached_readme {
                r.clone()
            } else {
                req.default_readme.to_string()
            }
        }
        EtagGetOutcome::Unauthorized => {
            auth_attempt.check_401(401, &format!("op=detail-readme id={}", req.log_id));
            if let Some(r) = req.cached_readme {
                r.clone()
            } else {
                req.default_readme.to_string()
            }
        }
        EtagGetOutcome::Failed => {
            if let Some(r) = req.cached_readme {
                r.clone()
            } else {
                req.default_readme.to_string()
            }
        }
    };
    (text, etag_write, step)
}

/// 已有官方图标或七天内确认缺图时，跳过全部网络探测。
async fn probe_repo_icon(
    api_client: &reqwest::Client,
    headers: Option<&HeaderMap>,
    owner: &str,
    repo: &str,
    branch: &str,
    official_icon: &str,
    iconless: bool,
) -> (Option<crate::icons::ProbedIcon>, String, Option<EtagWrite>) {
    if crate::icons::is_official_icon(official_icon) {
        return (None, "icon:official".into(), None);
    }
    if iconless {
        return (None, "icon:cached_miss".into(), None);
    }
    let icon_client = crate::forge::http::icon_client();
    let hit = match crate::icons::probe_live_branch(
        &icon_client,
        api_client,
        headers,
        owner,
        repo,
        Some(branch),
    )
    .await
    {
        Ok(Some((url, level))) => crate::icons::ProbedIcon {
            url,
            source: crate::icons::source_for_level(level),
        },
        Ok(None) => {
            return (
                None,
                "icon:miss".into(),
                Some(EtagWrite {
                    url: crate::icons::iconless_key(owner, repo),
                    etag: String::new(),
                    payload: String::new(),
                    timestamp: crate::now_secs(),
                }),
            )
        }
        Err(_) => return (None, "icon:unchecked".into(), None),
    };
    let step = format!("icon:{}", hit.source);
    (Some(hit), step, None)
}

fn same_attachment(
    old: &crate::models::ReleaseAsset,
    raw: &GitHubAssetResponse,
    has_manifest: bool,
) -> bool {
    // 发布正文中的摘要优先。只有存在独立清单时，旧详情才可能持有清单提供的摘要。
    let prior = old.sha256.as_deref().filter(|_| has_manifest);
    old.upstream_id == raw.id.filter(|id| *id > 0).map(|id| id.to_string())
        && old.download_url == raw.browser_download_url
        && old.size_bytes == raw.size
        && same_digest(old.sha256.as_deref(), published_sha256(raw).or(prior))
}

fn same_digest(old: Option<&str>, new: Option<&str>) -> bool {
    match (old, new) {
        (Some(left), Some(right)) => left.eq_ignore_ascii_case(right),
        (None, None) => true,
        _ => false,
    }
}

/// Compare the visible release against the raw response belonging to the current
/// conditional request. Tag and local timestamp cannot identify a same-tag re-upload.
pub(crate) fn release_projection_matches(
    existing: &AppDetail,
    release: &crate::github::models::GitHubReleaseResponse,
) -> bool {
    matching_projection(existing, release, ProjectionMode::Exact).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProjectionMode {
    Exact,
    Replay,
}

fn matching_projection(
    existing: &AppDetail,
    release: &crate::github::models::GitHubReleaseResponse,
    mode: ProjectionMode,
) -> Option<Vec<crate::models::ReleaseAsset>> {
    if existing.core.latest_version.trim() != release.tag_name.trim() {
        return None;
    }
    let previous: HashMap<_, _> = existing
        .releases
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();
    if previous.len() != existing.releases.len() {
        return None;
    }
    let manifests: Vec<_> = release
        .assets
        .iter()
        .filter(|a| yezi_assets::is_checksum_manifest_asset(&a.name.to_ascii_lowercase()))
        .collect();
    // 对照原始清单核验所有旧附件，包括本次分类会排除的符号包等。
    let mut matched = 0;
    let mut checksums = HashMap::new();
    for raw in &release.assets {
        if let Some(old) = previous.get(raw.name.as_str()) {
            if !same_attachment(old, raw, !manifests.is_empty()) {
                return None;
            }
            matched += 1;
            if let Some(sha) = &old.sha256 {
                checksums.insert(old.name.clone(), sha.clone());
            }
        }
    }
    if matched != previous.len() {
        return None;
    }
    let projected = build_release_assets(
        &release.assets,
        &checksums,
        &existing.core.repo,
        yezi_assets::TargetHost::current(),
    );
    if mode == ProjectionMode::Exact && projected.assets.len() != previous.len() {
        return None;
    }
    for asset in &projected.assets {
        if previous.contains_key(asset.name.as_str()) {
            continue;
        }
        if mode == ProjectionMode::Exact
            || asset.kind != "portable_tarball"
            || manifests.iter().any(|a| {
                checksum::infer_per_asset_checksum_target(&a.name)
                    .is_none_or(|target| target.eq_ignore_ascii_case(&asset.name))
            })
        {
            return None;
        }
    }
    Some(projected.assets)
}

pub(crate) fn needs_release_replay(detail: &AppDetail) -> bool {
    detail.core.forge.as_deref() == Some("github")
        && detail.release.as_ref().is_some_and(|record| {
            record.status == crate::models::ReleaseStatus::Available
                && !record.asset_ids.is_empty()
                && yezi_assets::context::needs_raw_replay(&detail.releases, &record.asset_ids)
        })
}

/// 仅在完整发布身份一致时重放本地正文。若缺失的文件可能有独立校验清单，
/// 无法从可见资产还原其校验结果，仍需走正常的在线重验。
pub(crate) fn replay_cached_release(
    detail: &mut AppDetail,
    repo: &str,
    etag: Option<&str>,
    projected: Option<&str>,
    payload: Option<&str>,
) -> Option<()> {
    let record = detail.release.as_ref()?;
    if !record.repo.eq_ignore_ascii_case(repo) || etag?.is_empty() || etag != projected {
        return None;
    }
    let payload = payload?;
    let raw: super::models::GitHubReleaseResponse = serde_json::from_str(payload).ok()?;
    let id = raw
        .node_id
        .clone()
        .or_else(|| raw.id.map(|id| id.to_string()))?;
    if raw.draft
        || raw.prerelease
        || raw.tag_name != detail.core.latest_version
        || record.id.as_ref() != Some(&id)
        || super::update_releases::rest_asset_ids(&raw.assets)? != record.asset_ids
    {
        return None;
    }
    detail.releases = matching_projection(detail, &raw, ProjectionMode::Replay)?;
    Some(())
}

fn published_sha256(asset: &GitHubAssetResponse) -> Option<&str> {
    asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| yezi_model::digest::is_sha256_hex(d))
}

fn build_release_assets(
    assets: &[GitHubAssetResponse],
    checksums: &HashMap<String, String>,
    repo: &str,
    host: yezi_assets::TargetHost,
) -> crate::release_assets::AnalyzedRelease {
    let mut evidence = checksums.clone();
    let mut seen = std::collections::HashSet::new();
    let mut ambiguous = std::collections::HashSet::new();
    for asset in assets {
        if !seen.insert(asset.name.as_str()) {
            ambiguous.insert(asset.name.as_str());
        }
        if let Some(sha) = published_sha256(asset) {
            if evidence
                .get(&asset.name)
                .is_some_and(|other| !sha.eq_ignore_ascii_case(other))
            {
                ambiguous.insert(asset.name.as_str());
            }
            evidence.insert(asset.name.clone(), sha.to_ascii_lowercase());
        }
    }
    // Conflicting published digests or duplicate asset names must not become
    // an unverified or differently selected download when the list is ranked.
    let mut raw = crate::release_assets::RawAsset::from_github_assets(assets);
    raw.retain(|a| !ambiguous.contains(a.name));
    crate::release_assets::analyze_release(
        &raw,
        &evidence,
        repo,
        host,
        crate::release_assets::SizeGate::Strict,
    )
}

/// 统计回写 seam：stars/forks 取实时 repo 真值（缺失回退收录库），
/// license/homepage 优先取收录库有效配置，缺失或占位回退 repo 真值。
struct DetailStats {
    stars: u64,
    forks: u64,
    license: String,
    homepage: Option<String>,
}

fn resolve_detail_stats(
    repo_info: Option<&GitHubRepoResponse>,
    catalog_item: Option<&CatalogItem>,
    owner: &str,
    repo: &str,
) -> DetailStats {
    let stars = repo_info
        .and_then(|r| r.stargazers_count)
        .or_else(|| catalog_item.map(|i| i.stars))
        .unwrap_or(0);
    let forks = repo_info
        .and_then(|r| r.forks_count)
        .or_else(|| catalog_item.map(|i| i.forks))
        .unwrap_or(0);
    let curated_license = catalog_item
        .map(|i| i.license.trim())
        .filter(|l| CatalogItem::is_concrete_license(l))
        .map(str::to_string);
    let remote_license = repo_info
        .and_then(|r| r.license.as_ref())
        .and_then(crate::github::models::GitHubLicense::resolve);
    let license = curated_license
        .or(remote_license)
        .or_else(|| catalog_item.map(|i| i.license.trim().to_string()))
        // 未知协议显式记为 "unknown"，不伪装为已验证开源协议。
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    let homepage = resolve_homepage(
        repo_info.and_then(|r| r.homepage.as_deref()),
        catalog_item.and_then(|i| i.homepage.as_deref()),
        "github.com",
        owner,
        repo,
    );
    DetailStats {
        stars,
        forks,
        license,
        homepage,
    }
}

/// 简介治愈 seam：未收录仓 external_synth 占位回填 repo 真简介；
/// 已收录仓人工精校优先，不覆盖 desc / description_en。
fn resolve_effective_descriptions(
    catalog_item: Option<&CatalogItem>,
    desc: String,
    repo_info: Option<&GitHubRepoResponse>,
) -> (String, Option<String>) {
    let base_description_en = catalog_item.and_then(|i| i.description_en.clone());
    let repo_real_desc: Option<String> = repo_info
        .and_then(|r| r.description.clone())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .filter(|s| !is_placeholder_description(s));
    let effective_desc: String = if catalog_item.is_none() && is_placeholder_description(&desc) {
        match repo_real_desc.clone() {
            Some(real) => real,
            None => desc,
        }
    } else {
        desc
    };
    let effective_description_en: Option<String> = if catalog_item.is_none() {
        match base_description_en {
            Some(ref e) if !is_placeholder_description(e) => Some(e.clone()),
            base => repo_real_desc.or(base),
        }
    } else {
        base_description_en
    };
    (effective_desc, effective_description_en)
}

/// 草稿尚未进入目录，直接查询编辑中的发布仓，不读取同 ID 的运行时详情缓存。
pub async fn draft_release(
    item: &CatalogItem,
    token: Option<&str>,
    api_base: Option<&str>,
) -> Result<(String, Vec<String>), String> {
    let target = item.effective_release_repo()?;
    let (owner, repo) = target.split_once('/').ok_or("release_repo")?;
    let endpoint = crate::github::github_latest_release_endpoint(owner, repo);
    let headers = super::http::token_headers(token);
    let attempt = yezi_net::signals::AuthAttempt::for_headers(None, &headers);
    let (result, _, partial) = super::http::get_with_etag_diag_inner(
        &crate::forge::http::api_client(),
        &endpoint,
        api_base,
        &headers,
        None,
        None,
    )
    .await;
    if matches!(result, EtagGetOutcome::Unauthorized) {
        attempt.check_401(401, "op=draft-release");
    }
    if partial {
        return Err("release_repo: 发布响应不完整，请重试".into());
    }
    let EtagGetOutcome::Fresh { text, .. } = result else {
        return Err("release_repo: 暂时无法获取发布信息".into());
    };
    let release: super::models::GitHubReleaseResponse =
        serde_json::from_str(&text).map_err(|_| "release_repo: 发布响应不完整")?;
    if release.tag_name.trim().is_empty() {
        return Err("release_repo: 发布响应不完整，请重试".into());
    }
    if release.draft || release.prerelease {
        return Err("release_repo: 暂无可用发布版本".into());
    }
    let platforms = super::detail_assets::lite_platforms_for_github_assets(&release.assets, None);
    Ok((release.tag_name, platforms))
}

impl CatalogService {
    /// GitHub 完整详情拉取：release / repo 并发 ETag 条件请求，README、图标探测与
    /// `Checksum Manifest` 并发补齐。`api_base` 仅换请求前缀（测试指向本地 mock），缓存键不变。
    pub async fn fetch_app_detail(
        &self,
        id: &str,
        mut prefetch: DetailEtagPrefetch,
        mut cached_detail: Option<AppDetail>,
        token: Option<&str>,
        api_base: Option<&str>,
        host: yezi_assets::TargetHost,
    ) -> Result<DetailFetchOutput, FetchFailure> {
        let mut diag = DetailFetchDiag::default();
        let checksum_host = checksum_host_stamp(host);
        let DetailIdentity {
            owner,
            repo,
            name,
            desc,
            icon,
            icon_bg,
            catalog_item,
        } = resolve_detail_identity(self, id)?;

        // 详情请求可能携带 Token，固定使用 API 连接池。
        let client = &crate::forge::http::api_client();

        let base_headers = crate::github::http::token_headers(token);

        let target = self.get_release_coordinates(id)?;
        let release_repo = format!("{}/{}", target.owner, target.repo);
        let split = !release_repo.eq_ignore_ascii_case(&format!("{owner}/{repo}"));
        let release_url =
            crate::github::github_latest_release_endpoint(&target.owner, &target.repo);
        let repo_url = crate::github::github_repo_endpoint(&owner, &repo);
        let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, &base_headers);
        let ((release_outcome, rel_diag, partial), (repo_info, repo_etag_write, repo_diag)) = tokio::join!(
            crate::github::http::get_with_etag_diag_inner(
                client,
                &release_url,
                api_base,
                &base_headers,
                prefetch.release_etag.as_deref(),
                None,
            ),
            fetch_repo_info(
                client,
                api_base,
                &base_headers,
                &repo_url,
                prefetch.repo_etag.as_deref(),
                prefetch.repo_payload.take(),
                id,
            )
        );
        let mut etag_writes: Vec<EtagWrite> = Vec::new();
        if let Some(w) = repo_etag_write {
            etag_writes.push(w);
        }
        diag.steps.push(rel_diag.step_label("rel"));
        diag.steps.push(repo_diag.step_label("repo"));
        let release_failure = crate::github::http::failure_kind(&rel_diag);
        diag.rate_summary = rel_diag.rate_summary.or(repo_diag.rate_summary);

        // get_with_etag_diag 已做限流上报。
        let is_auth_unauthorized = matches!(release_outcome, EtagGetOutcome::Unauthorized);
        if is_auth_unauthorized {
            auth_attempt.check_401(401, &format!("op=detail-release id={id}"));
        }

        use crate::models::{ReleaseRecord, ReleaseStatus};
        let raw = match &release_outcome {
            EtagGetOutcome::Fresh { text, .. } => Some(text.as_str()),
            EtagGetOutcome::NotModified => prefetch.release_payload.as_deref(),
            _ => None,
        };
        let require_evidence = split || prefetch.require_release_status;
        let valid = !partial
            && raw.is_some_and(|raw| {
                serde_json::from_str::<super::models::GitHubReleaseResponse>(raw).is_ok_and(|r| {
                    !r.draft
                        && !r.prerelease
                        && !r.tag_name.trim().is_empty()
                        && (!require_evidence || r.id.is_some() || r.node_id.is_some())
                })
            });
        let empty = if require_evidence && rel_diag.status == Some(404) {
            super::release_fetch::confirmed_empty(
                client,
                &release_url,
                api_base,
                &base_headers,
                None,
            )
            .await
        } else {
            Ok(false)
        };
        if prefetch.require_release_status && !valid && empty != Ok(true) {
            // 交给详情仓储回退同一来源的过期行，不用目录默认版本覆盖它。
            return Err(FetchFailure::new(
                empty.err().unwrap_or(release_failure),
                "暂时无法获取发布信息",
            ));
        }
        let empty = empty == Ok(true);
        let unavailable = split && !valid && !empty;
        let release_outcome = if partial || (raw.is_some() && !valid) {
            EtagGetOutcome::Failed
        } else {
            release_outcome
        };
        let mut confirmed_release = match &release_outcome {
            EtagGetOutcome::Fresh { text, .. } => Some(text.as_str()),
            EtagGetOutcome::NotModified => prefetch.release_payload.as_deref(),
            _ => None,
        }
        .and_then(|raw| {
            crate::db::release_evidence::ReleaseEvidence::from_rest_tracked(
                raw,
                prefetch.tracked_asset.as_deref(),
            )
        });
        // 完整请求的 CAS 保护同一份缓存。304 续期及无验证器的 200 也参与本地库日期投影。
        if empty {
            confirmed_release = Some(Default::default());
        }
        let release_not_modified = matches!(release_outcome, EtagGetOutcome::NotModified);
        if release_not_modified {
            if let Some((etag, payload)) = prefetch
                .release_etag
                .as_ref()
                .zip(prefetch.release_payload.as_ref())
                .filter(|_| self.is_local_only(id))
            {
                etag_writes.push(EtagWrite {
                    url: release_url.clone(),
                    etag: etag.clone(),
                    payload: payload.clone(),
                    timestamp: crate::now_secs(),
                });
            }
            if let Some(mut detail) = reuse_304_cached(
                cached_detail.as_ref(),
                catalog_item.as_ref(),
                &prefetch,
                &checksum_host,
            ) {
                if let Some(ref ri) = repo_info {
                    apply_304_repo_refresh(&mut detail, ri, catalog_item.as_ref(), &owner, &repo);
                }
                diag.steps.push("reuse_304".to_string());
                return Ok(DetailFetchOutput {
                    detail,
                    etag_writes,
                    release_cache_written: false,
                    release_without_validator: false,
                    confirmed_release,
                    icon_resolution: None,
                    diag,
                });
            }
        }

        let synthesized_empty_failure: bool;
        let release_resp = if empty || unavailable {
            synthesized_empty_failure = unavailable;
            super::models::GitHubReleaseResponse::default()
        } else {
            match super::release_fetch::decide_detail_release(
                super::release_fetch::DetailReleaseInput {
                    outcome: &release_outcome,
                    cached_payload: prefetch.release_payload.as_deref(),
                    cached_detail: &mut cached_detail,
                    catalog_default_version: catalog_item
                        .as_ref()
                        .map(|i| i.default_version.as_str()),
                    catalog_description_en: catalog_item
                        .as_ref()
                        .and_then(|i| i.description_en.as_deref()),
                    repo_ok: repo_info.is_some(),
                    is_auth_unauthorized,
                },
            )? {
                super::release_fetch::DetailReleaseDecision::ReuseStale(mut existing) => {
                    // 预读已排除与本地发布证据冲突的正文。失败时只重放同一代投影，不续期。
                    if needs_release_replay(&existing) {
                        replay_cached_release(
                            &mut existing,
                            &release_repo,
                            prefetch.release_etag.as_deref(),
                            prefetch.projected_release_etag.as_deref(),
                            prefetch.release_payload.as_deref(),
                        );
                    }
                    super::detail_assets::heal_cached_detail(&mut existing, catalog_item.as_ref());
                    diag.steps.push("reuse_stale".to_string());
                    return Ok(DetailFetchOutput {
                        detail: *existing,
                        etag_writes,
                        release_cache_written: false,
                        release_without_validator: false,
                        confirmed_release,
                        icon_resolution: None,
                        diag,
                    });
                }
                super::release_fetch::DetailReleaseDecision::Proceed {
                    release,
                    synthesized_empty_failure: syn,
                } => {
                    synthesized_empty_failure = syn;
                    release
                }
            }
        };
        let full_etag = match &release_outcome {
            EtagGetOutcome::Fresh { etag, .. } => etag.as_deref(),
            EtagGetOutcome::NotModified => prefetch.release_etag.as_deref(),
            _ => None,
        };
        let same_projection_generation = permits_cached_projection(
            &release_resp,
            full_etag,
            prefetch.projected_release_etag.as_deref(),
        );
        if let Some(etag) = full_etag.filter(|_| !synthesized_empty_failure) {
            etag_writes.push(EtagWrite {
                url: projection_etag_key(&release_url),
                etag: etag.to_owned(),
                payload: checksum_host.clone(),
                timestamp: crate::github::http::now_secs(),
            });
        }
        let release_without_validator =
            empty || matches!(&release_outcome, EtagGetOutcome::Fresh { etag: None, .. });
        let release_cache_written = match release_outcome {
            EtagGetOutcome::Fresh { etag, text } if !empty && !unavailable => {
                let has_validator = etag.is_some();
                if has_validator || self.is_local_only(id) {
                    etag_writes.push(EtagWrite {
                        url: release_url.clone(),
                        etag: etag.unwrap_or_default(),
                        payload: text,
                        timestamp: crate::github::http::now_secs(),
                    });
                }
                has_validator
            }
            EtagGetOutcome::Unauthorized | EtagGetOutcome::Failed
                if cached_detail.is_none()
                    && prefetch.release_payload.is_none()
                    && repo_info.is_some() =>
            {
                diag.steps.push("rel_fail_repo_ok_empty".to_string());
                false
            }
            _ => false,
        };

        let version_changed = cached_detail
            .as_ref()
            .map(|c| c.core.latest_version != release_resp.tag_name)
            .unwrap_or(true);
        let has_cached_readme = cached_detail
            .as_ref()
            .map(|c| !c.readme_markdown.trim().is_empty())
            .unwrap_or(false);
        let cached_readme = cached_detail.as_ref().map(|c| c.readme_markdown.clone());

        let readme_url = crate::github::github_readme_endpoint(&owner, &repo);
        let mut readme_headers = base_headers.clone();
        readme_headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github.v3.raw"),
        );
        let default_readme = placeholder_readme(&name, &desc);
        let probe_branch: String = repo_info
            .as_ref()
            .and_then(|r| r.default_branch.clone())
            .map(|b| b.trim().to_string())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "HEAD".to_string());
        let has_token = token.map(|t| !t.trim().is_empty()).unwrap_or(false);
        let now_secs = crate::github::http::now_secs();
        let same_asset_projection = same_projection_generation
            && cached_detail
                .as_ref()
                .is_some_and(|old| release_projection_matches(old, &release_resp));
        let same_checksum_host = permits_cached_checksum_host(
            &release_resp,
            prefetch.projected_checksum_host.as_deref(),
            &checksum_host,
        );
        let skip_checksum =
            should_skip_checksum_fetch(cached_detail.as_ref(), version_changed, now_secs)
                && same_asset_projection
                && same_checksum_host;
        let checksum_candidates: Vec<(&str, &str)> = release_resp
            .assets
            .iter()
            .map(|a| (a.name.as_str(), a.browser_download_url.as_str()))
            .collect();
        let (
            (raw_readme, readme_etag_write, readme_step),
            (probed_hit, icon_step, icon_miss),
            ((mut checksums, chk_step, chk_why), apk_checksums),
        ) = tokio::join!(
            fetch_readme_markdown(ReadmeFetch {
                client,
                api_base,
                url: &readme_url,
                headers: &readme_headers,
                etag: prefetch.readme_etag.as_deref(),
                payload: prefetch.readme_payload.as_ref(),
                version_changed,
                has_cached_readme,
                cached_readme: cached_readme.as_ref(),
                default_readme: &default_readme,
                log_id: id,
            }),
            probe_repo_icon(
                client,
                has_token.then_some(&base_headers),
                &owner,
                &repo,
                &probe_branch,
                &icon,
                prefetch.iconless,
            ),
            async {
                if host.os == yezi_assets::DetectedOs::Android {
                    let (hashes, evidence) =
                        checksum::fetch_apk_checksums(&release_resp, &release_repo, host).await;
                    let step = format!("chk:apk({})", hashes.len());
                    ((hashes, step, None), Some(evidence))
                } else {
                    (
                        fetch_checksum_table(&checksum_candidates, client, skip_checksum, host)
                            .await,
                        None,
                    )
                }
            }
        );
        if let Some(w) = readme_etag_write {
            etag_writes.push(w);
        }
        diag.steps.push(readme_step);
        etag_writes.extend(icon_miss);
        diag.steps.push(icon_step);
        diag.icon_source = probed_hit.as_ref().map(|p| p.source.to_string());
        diag.steps.push(chk_step);
        diag.checksum_why = chk_why;
        let probed_with_level =
            probed_hit.map(|p| (crate::icons::ProbeIconLevel::from_source(p.source), p.url));

        let DetailStats {
            stars: latest_stars,
            forks: latest_forks,
            license: latest_license,
            homepage: latest_homepage,
        } = resolve_detail_stats(repo_info.as_ref(), catalog_item.as_ref(), &owner, &repo);

        let extracted_logo = Self::extract_logo_from_readme(&raw_readme, &owner, &repo);
        let readme_markdown = Self::rewrite_readme_images(&raw_readme, &owner, &repo);

        // A change in eligibility is not a new release. Preserve trusted
        // hashes for the exact same assets from the same validator; freshly
        // returned manifests still go through normal digest agreement.
        if apk_checksums.is_none()
            && same_asset_projection
            && !same_checksum_host
            && release_not_modified
        {
            for asset in cached_detail.iter().flat_map(|d| &d.releases) {
                if let Some(sha) = asset.sha256.as_ref().filter(|_| {
                    asset
                        .upstream_id
                        .as_deref()
                        .and_then(|id| id.parse::<std::num::NonZeroU64>().ok())
                        .is_some()
                }) {
                    checksums
                        .entry(asset.name.clone())
                        .or_insert_with(|| sha.clone());
                }
            }
        }
        let analyzed = build_release_assets(&release_resp.assets, &checksums, &repo, host);
        let releases = analyzed.assets;

        let final_platforms = super::detail_assets::resolve_platforms_catalog_first(
            analyzed.platforms,
            catalog_item.as_ref().map(|i| i.platforms.as_slice()),
        );

        let icon_resolution =
            crate::icons::pick_detail_icon_with_level(&icon, probed_with_level, extracted_logo);
        let final_icon = icon_resolution.icon.clone();

        let (effective_desc, effective_description_en) =
            resolve_effective_descriptions(catalog_item.as_ref(), desc, repo_info.as_ref());

        let release = ReleaseRecord {
            apk_checksums,
            asset_count: Some(release_resp.assets.len()),
            asset_ids: super::update_releases::rest_asset_ids(&release_resp.assets)
                .unwrap_or_default(),
            repo: release_repo,
            id: release_resp
                .node_id
                .or_else(|| release_resp.id.map(|id| id.to_string())),
            page: release_resp
                .html_url
                .filter(|url| url.starts_with("https://github.com/")),
            date: confirmed_release
                .as_ref()
                .and_then(crate::db::release_evidence::ReleaseEvidence::date),
            status: if empty {
                ReleaseStatus::Empty
            } else if !valid {
                ReleaseStatus::Unavailable
            } else {
                ReleaseStatus::Available
            },
        };
        let mut detail = AppDetail {
            release_target: None,
            release: Some(release),
            core: AppCore {
                id: id.to_string(),
                name,
                description_en: effective_description_en,
                owner,
                repo,
                icon: final_icon,
                icon_bg,
                description: effective_desc,
                stars: latest_stars,
                forks: latest_forks,
                license: latest_license,
                latest_version: release_resp.tag_name,
                is_verified: catalog_item
                    .as_ref()
                    .map(|i| i.is_verified)
                    .unwrap_or(false),
                category: catalog_item
                    .as_ref()
                    .map(|i| i.category.clone())
                    .unwrap_or_else(|| "system".to_string()),
                category_name: catalog_item
                    .as_ref()
                    .map(|i| i.category_name.clone())
                    .unwrap_or_else(|| "系统实用".to_string()),
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: latest_homepage,
                platforms: final_platforms,
                is_cataloged: None,
                source: None,
                status: None,
                added_at: catalog_item.as_ref().and_then(|i| i.added_at.clone()),
                released_at: catalog_item.as_ref().and_then(|i| i.released_at.clone()),
                alternatives: catalog_item
                    .as_ref()
                    .map(crate::github::alternatives::resolved_alternatives)
                    .unwrap_or_default(),
            },
            changelog: release_resp.body.unwrap_or_default(),
            readme_markdown,
            readme_variants: if version_changed {
                None
            } else {
                cached_detail
                    .as_ref()
                    .and_then(|c| c.readme_variants.clone())
                    .filter(|v| !v.is_empty())
            },
            releases,
            cached_at: Some(crate::github::http::now_secs()),
            is_stale: if synthesized_empty_failure {
                Some(true)
            } else {
                None
            },
            is_private: repo_info
                .as_ref()
                .and_then(|r| r.private)
                .unwrap_or_else(|| cached_detail.as_ref().is_some_and(|c| c.is_private)),
        };
        if let Some(ref item) = catalog_item {
            item.overlay_detail(&mut detail);
        }
        if unavailable {
            if let Some(cached) = cached_detail.filter(|d| {
                d.release.as_ref().is_some_and(|old| {
                    detail
                        .release
                        .as_ref()
                        .is_some_and(|current| old.repo.eq_ignore_ascii_case(&current.repo))
                })
            }) {
                detail.releases = cached.releases;
            }
        }
        Ok(DetailFetchOutput {
            detail,
            etag_writes,
            release_cache_written,
            release_without_validator,
            confirmed_release,
            icon_resolution: Some(icon_resolution),
            diag,
        })
    }
}

#[tokio::test]
async fn detail_icon_probe_respects_closed_network_budget() {
    let signals =
        crate::RuntimeSignals::with_hub(std::sync::Arc::new(yezi_net::events::EventHub::default()));
    signals.tasks().icon_network().close();
    let client = crate::forge::http::api_client();
    let (_, step, miss) = signals
        .scope(probe_repo_icon(
            &client,
            None,
            "acme",
            "unavailable-test-icon",
            "main",
            "",
            false,
        ))
        .await;
    assert_eq!(step, "icon:unchecked");
    assert!(miss.is_none());
}
