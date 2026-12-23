//! 统一图标补探与流式调度（只做探测与调度，不触 DB/fs）。

use super::probe::ProbeUnchecked;
use futures_util::StreamExt;
use std::collections::HashSet;
use std::path::PathBuf;

/// 单个图标补探任务（`id` 为小写 `owner/repo`）。
#[derive(Debug, Clone)]
pub struct IconFetchJob {
    pub id: String,
    pub owner: String,
    pub repo: String,
    pub ctx: IconFetchCtx,
}

/// 待补探仓库坐标（`id` 归一小写 + `owner`/`repo`）。
#[derive(Debug, Clone)]
pub struct RepoCoord {
    pub id: String,
    pub owner: String,
    pub repo: String,
}

impl RepoCoord {
    /// 附加补探上下文成完整任务。
    pub fn into_job(self, ctx: IconFetchCtx) -> IconFetchJob {
        IconFetchJob {
            id: self.id,
            owner: self.owner,
            repo: self.repo,
            ctx,
        }
    }
}

pub use yezi_model::icon_meta::{IconFetchCtx, IconReadyPayload};

/// 根据详情图标 URL 启发式推断轮换级别（2=SimpleIcons，4=README，3=仓库树）。
pub(crate) fn level_for_detail_icon(icon_trimmed: &str) -> i32 {
    let u = icon_trimmed.trim();
    let lower = u.to_lowercase();
    if lower.contains("simpleicons.org") {
        2
    } else if u.contains("/blob/")
        || u.contains("/HEAD/")
        || lower.contains("readme")
        || lower.contains("user-images.githubusercontent.com")
        || lower.contains("camo.githubusercontent.com")
        || lower.contains("github.com/user-attachments/assets/")
    {
        4
    } else {
        3
    }
}

pub(crate) fn is_body_image_url(url: &str) -> bool {
    super::probe::is_readme_body_image(url)
}

/// 将 owner/repo 归一化为小写图标键。
pub fn icon_key(owner: &str, repo: &str) -> String {
    crate::forge::canonical_app_id_from_parts(owner, repo)
}

/// 由任务与探测结果构建 `IconReadyPayload`。
pub fn icon_ready_payload(
    job: &IconFetchJob,
    path: PathBuf,
    url: String,
    level: i32,
    via: &str,
) -> IconReadyPayload {
    IconReadyPayload {
        id: icon_key(&job.owner, &job.repo),
        path,
        url,
        level,
        via: via.to_owned(),
        context: job.ctx.clone(),
    }
}

/// 发送 `CoreEvent::IconReady` 事件。
pub fn emit_icon_ready(hub: &crate::events::EventHub, payload: &IconReadyPayload) {
    hub.emit(crate::events::CoreEvent::IconReady(payload.clone()));
}

/// L2 探测：SimpleIcons 品牌库（免鉴权），超时取配置或回退 8s。
pub(crate) async fn probe_l2_simple(
    client: &reqwest::Client,
    owner: &str,
    repo: &str,
) -> Option<String> {
    check_simple_icons(client, owner, repo).await.ok().flatten()
}

async fn check_simple_icons(
    client: &reqwest::Client,
    owner: &str,
    repo: &str,
) -> Result<Option<String>, ProbeUnchecked> {
    let signals = crate::RuntimeSignals::scoped();
    let _network = match &signals {
        Some(sig) => Some(
            sig.tasks()
                .icon_network()
                .acquire()
                .await
                .map_err(|_| ProbeUnchecked)?,
        ),
        None => None,
    };
    let hit = tokio::time::timeout(
        crate::config::api_timeout_capped(std::time::Duration::from_secs(8)),
        super::probe::probe_simple_icons(client, owner, repo),
    )
    .await
    .map_err(|_| ProbeUnchecked)??;
    Ok(hit.map(|h| h.url).filter(|u| !u.trim().is_empty()))
}

/// L3 探测：Git Trees 全库评分（需鉴权头，无 headers 时不查以保护匿名配额）。
/// `Ok(None)` 表示文件树里确定没有可用图标。
pub(crate) async fn probe_l3_trees(
    client: &reqwest::Client,
    slow_headers: Option<&reqwest::header::HeaderMap>,
    owner: &str,
    repo: &str,
) -> Result<Option<String>, ProbeUnchecked> {
    check_trees(client, slow_headers, owner, repo, None).await
}

async fn check_trees(
    client: &reqwest::Client,
    slow_headers: Option<&reqwest::header::HeaderMap>,
    owner: &str,
    repo: &str,
    branch: Option<&str>,
) -> Result<Option<String>, ProbeUnchecked> {
    let hdrs = slow_headers.ok_or(ProbeUnchecked)?;
    let signals = crate::RuntimeSignals::scoped();
    let _network = match &signals {
        Some(sig) => {
            let network = sig.tasks().icon_network();
            Some(network.acquire().await.map_err(|_| ProbeUnchecked)?)
        }
        None => None,
    };
    if let Some(branch) = branch.filter(|b| !b.is_empty()) {
        return super::probe::probe_trees(client, hdrs, owner, repo, branch)
            .await
            .map(|hit| hit.map(|i| i.url));
    }
    let branches = super::probe::resolve_probe_branches(client, hdrs, owner, repo).await;
    let mut verdict = Err(ProbeUnchecked);
    for branch in &branches {
        verdict = super::probe::probe_trees(client, hdrs, owner, repo, branch).await;
        if matches!(verdict, Ok(Some(_))) {
            break;
        }
    }
    verdict.map(|icon| icon.map(|icon| icon.url))
}

/// 匿名探测（仅走免鉴权 L2，不触碰 Trees API）。
pub(crate) async fn probe_anon_simple(
    client: &reqwest::Client,
    owner: &str,
    repo: &str,
) -> Option<String> {
    probe_l2_simple(client, owner, repo).await
}

/// 单仓 live 探测（L2 → L3，快路径命中即返回），`slow_headers` 为 `None` 时仅探 L2。
/// `Ok(None)` 表示 L2 未命中且文件树里确定没有可用图标。
pub(crate) async fn probe_single_live(
    icon_client: &reqwest::Client,
    api_client: &reqwest::Client,
    slow_headers: Option<&reqwest::header::HeaderMap>,
    owner: &str,
    repo: &str,
) -> Result<Option<(String, i32)>, ProbeUnchecked> {
    probe_live_branch(icon_client, api_client, slow_headers, owner, repo, None).await
}

pub(crate) async fn probe_live_branch(
    icon_client: &reqwest::Client,
    api_client: &reqwest::Client,
    slow_headers: Option<&reqwest::header::HeaderMap>,
    owner: &str,
    repo: &str,
    branch: Option<&str>,
) -> Result<Option<(String, i32)>, ProbeUnchecked> {
    let simple = check_simple_icons(icon_client, owner, repo).await;
    if let Ok(Some(url)) = simple {
        return Ok(Some((url, 2)));
    }
    if let Some(url) = check_trees(api_client, slow_headers, owner, repo, branch).await? {
        return Ok(Some((url, 3)));
    }
    simple.map(|_| None)
}

/// 计算整批补探的总超时上限（按批次数伸缩，下界为 `cfg_total_secs`）。
pub(crate) fn scaled_total_timeout(
    jobs_len: usize,
    pool: usize,
    timeout_each: std::time::Duration,
    cfg_total_secs: u64,
) -> std::time::Duration {
    let pool = pool.max(1);
    let batches = jobs_len.div_ceil(pool).max(1) as u64;
    let scaled_secs = batches.saturating_mul(timeout_each.as_secs().max(1));
    std::time::Duration::from_secs(cfg_total_secs.max(1).max(scaled_secs))
}

/// 并发流式补探任务图标。命中 `Some((url, level))` 与确定没有图标 `None` 都交由 `settle` 回调落库，
/// 命中时另推送事件；没有定论的任务不回调。跳过 `iconless` 中的任务。
/// 开探前检查 `should_stop` 实现世代协作取消。
pub async fn fetch_icons_stream<C, F, Fut>(
    ctx: C,
    jobs: Vec<IconFetchJob>,
    token: Option<String>,
    cfg: crate::config::IconFetchConfig,
    iconless: HashSet<String>,
    settle: F,
    should_stop: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
) where
    C: Clone + Send + 'static,
    F: Fn(C, IconFetchJob, Option<(String, i32)>) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send,
{
    let jobs: Vec<_> = jobs
        .into_iter()
        .filter(|job| !iconless.contains(&job.id))
        .collect();
    if jobs.is_empty() {
        return;
    }
    // SimpleIcons 走无鉴权 icon_client，Trees 走带 Token 的 api_client。
    let icon_client = crate::forge::http::icon_client();
    let api_client = crate::forge::http::api_client();
    let slow_headers = token.as_deref().filter(|t| !t.trim().is_empty()).map(|t| {
        crate::forge::http::preset_headers(
            crate::forge::http::ApiPreset::GithubApi,
            Some(t),
            crate::forge::http::AuthScheme::Token,
        )
    });
    let pool = cfg.pool.max(1);
    let jobs_len = jobs.len();
    let timeout_each = crate::config::api_timeout_or(std::time::Duration::from_secs(10));
    let batch = futures_util::stream::iter(jobs.into_iter().map(|job| {
        let ctx = ctx.clone();
        let icon_client = icon_client.clone();
        let api_client = api_client.clone();
        let slow_headers = slow_headers.clone();
        let settle = settle.clone();
        let should_stop = should_stop.clone();
        async move {
            // 过期世代在开探前跳过；在飞任务仍交由 settle 按 gen 决定是否推送。
            if should_stop.as_ref().is_some_and(|stop| stop()) {
                return;
            }
            if let Ok(found) = probe_single_live(
                &icon_client,
                &api_client,
                slow_headers.as_ref(),
                &job.owner,
                &job.repo,
            )
            .await
            {
                settle(ctx, job, found).await;
            }
        }
    }))
    .buffer_unordered(pool)
    .for_each(|()| async {});
    let total = scaled_total_timeout(jobs_len, pool, timeout_each, cfg.total_timeout_secs);
    let _ = tokio::time::timeout(total, batch).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_icon_key_is_lowercased_owner_repo() {
        assert_eq!(icon_key("SuperMC5657", "YeZi"), "supermc5657/yezi");
        assert_eq!(icon_key("o", "r"), "o/r");
    }

    #[test]
    fn search_icon_ready_payload_shape() {
        let job = IconFetchJob {
            id: "o/r".to_string(),
            owner: "O".to_string(),
            repo: "R".to_string(),
            ctx: IconFetchCtx::Search {
                search_id: "7".to_string(),
                gen: 7,
            },
        };
        let p = icon_ready_payload(
            &job,
            PathBuf::from("/tmp/icons/r.png"),
            "https://cdn.simpleicons.org/r".to_string(),
            2,
            "live",
        );
        assert_eq!(p.id, "o/r");
        assert_eq!(p.path, PathBuf::from("/tmp/icons/r.png"));
        assert_eq!(p.level, 2);
        assert_eq!(p.via, "live");
        let v = serde_json::to_value(&p).unwrap();
        for f in ["id", "path", "level", "via", "context"] {
            assert!(v.get(f).is_some(), "missing field {f}");
        }
        assert!(v.get("key").is_none(), "unexpected key field must be gone");
        assert_eq!(v["context"]["kind"], "search");
        assert_eq!(v["context"]["search_id"], "7");
        let t = IconFetchCtx::Trend {
            board: "daily".to_string(),
            gen: 1,
        };
        assert_eq!(serde_json::to_value(&t).unwrap()["kind"], "trend");
        let s = IconFetchCtx::Starred { gen: 2 };
        assert_eq!(serde_json::to_value(&s).unwrap()["kind"], "starred");
    }

    #[test]
    fn scaled_total_timeout_stretches_with_pages() {
        let each = std::time::Duration::from_secs(10);
        assert_eq!(
            scaled_total_timeout(5, 5, each, 15),
            std::time::Duration::from_secs(15)
        );
        assert_eq!(
            scaled_total_timeout(12, 5, each, 15),
            std::time::Duration::from_secs(30)
        );
        assert_eq!(
            scaled_total_timeout(0, 5, each, 15),
            std::time::Duration::from_secs(15)
        );
        assert_eq!(
            scaled_total_timeout(5, 0, each, 15),
            std::time::Duration::from_secs(50)
        );
    }

    #[test]
    fn body_image_url_delegates_to_single_probe_source() {
        let body = [
            "https://raw.githubusercontent.com/o/r/main/docs/screenshot.png",
            "https://raw.githubusercontent.com/o/r/main/assets/preview.png",
            "https://img.shields.io/badge/x-y-green",
            "https://raw.githubusercontent.com/o/r/main/assets/banner.svg?sanitize=true",
            "https://raw.githubusercontent.com/o/r/main/docs/cover.png#frag",
        ];
        for u in body {
            assert!(is_body_image_url(u), "expected body: {u}");
            assert!(
                crate::icons::probe::is_readme_body_image(u),
                "single source must agree: {u}"
            );
        }
        let logos = [
            "https://raw.githubusercontent.com/o/r/main/assets/preview-logo.png",
            "https://raw.githubusercontent.com/o/r/main/assets/demo-icon.svg",
            "https://cdn.simpleicons.org/foo",
            "https://raw.githubusercontent.com/o/r/main/assets/logo.png",
            "https://raw.githubusercontent.com/o/r/main/assets/discover.png",
            "https://raw.githubusercontent.com/o/r/main/assets/badger-icon.png",
        ];
        for u in logos {
            assert!(!is_body_image_url(u), "expected legit logo kept: {u}");
            assert!(
                !crate::icons::probe::is_readme_body_image(u),
                "single source must agree: {u}"
            );
        }
    }

    #[test]
    fn level_for_detail_icon_classifies_l2_l3_l4_and_head_rewrites() {
        assert_eq!(
            level_for_detail_icon("https://cdn.simpleicons.org/rustdesk"),
            2
        );
        assert_eq!(
            level_for_detail_icon(
                "https://raw.githubusercontent.com/owner/repo/main/assets/icon.png"
            ),
            3
        );
        assert_eq!(
            level_for_detail_icon(
                "https://raw.githubusercontent.com/owner/repo/HEAD/docs/banner.png"
            ),
            4
        );
        assert_eq!(
            level_for_detail_icon("https://github.com/owner/repo/blob/main/logo.png"),
            4
        );
        assert_eq!(
            level_for_detail_icon("https://user-images.githubusercontent.com/1/2.png"),
            4
        );
        assert_eq!(
            level_for_detail_icon("https://camo.githubusercontent.com/abc/def"),
            4
        );
        assert_eq!(
            level_for_detail_icon("https://github.com/user-attachments/assets/1234-5678"),
            4
        );
    }
}
