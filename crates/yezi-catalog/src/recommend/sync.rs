use super::{is_github_affinity_enabled, should_sync_affinity_on_startup};
use crate::db::{Database, RepoRelation, UserRepoSignal};
use crate::github::developer_profile::EtagGetOutcome;
use crate::github::models::GitHubRepoResponse;
use crate::github::{GITHUB_API_BASE, GITHUB_STARRED_MAX_PAGE_SIZE};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// 跨周期启动增量同步冷却窗口：6 小时（21600 秒）。
/// 用户隔天或隔半个月重新打开应用时自动触发 ETag 条件请求同步。
pub const AFFINITY_SYNC_COOLDOWN_SECS: i64 = 6 * 3600;

/// 画像同步单端点最大翻页数（每页 100 条，至多拉取 5000 条仓库信号，避免极端账号耗尽配额或阻塞同步）。
pub const AFFINITY_SYNC_MAX_PAGES: u32 = 50;

/// 设置项键：最近一次完成 GitHub 画像信号同步的 Unix 秒级时间戳。
pub const SETTING_AFFINITY_GITHUB_SYNCED_AT: &str = "affinity_github_synced_at";

/// 设置项键：Star 列表已完成 `star+json` 格式同步（后续可正常使用 ETag 条件请求）。
pub const SETTING_AFFINITY_STARRED_FORMAT_UPGRADED: &str = "affinity_starred_format_upgraded";

/// 用户 GitHub Star 仓库画像同步端点（按页生成 canonical ETag 缓存键）。
pub fn affinity_starred_page_endpoint(page: u32) -> String {
    format!(
        "{}/user/starred?per_page={}&page={}",
        GITHUB_API_BASE,
        GITHUB_STARRED_MAX_PAGE_SIZE,
        page.max(1)
    )
}

/// 用户个人及 Fork 仓库画像同步端点（按页生成 canonical ETag 缓存键）。
pub fn affinity_owner_repos_page_endpoint(page: u32) -> String {
    format!(
        "{}/user/repos?type=owner&sort=updated&per_page={}&page={}",
        GITHUB_API_BASE,
        GITHUB_STARRED_MAX_PAGE_SIZE,
        page.max(1)
    )
}

/// 检查本地 `affinity_github_synced_at` 是否已过冷却期。
pub fn should_sync_affinity(db: &Database, now_secs: i64) -> bool {
    let last = db
        .get_setting(SETTING_AFFINITY_GITHUB_SYNCED_AT)
        .ok()
        .flatten()
        .and_then(|s| s.trim().parse::<i64>().ok());
    should_sync_affinity_on_startup(last, now_secs)
}

/// 派生后台异步任务执行 GitHub 画像信号静默同步，完成后广播 [`crate::events::CoreEvent::AffinityUpdated`]。
pub fn spawn_github_affinity_sync(
    db: Arc<Mutex<Database>>,
    _hub: Arc<crate::events::EventHub>,
    signals: crate::RuntimeSignals,
    token: String,
) {
    let clean = token.trim().to_string();
    if clean.is_empty() {
        return;
    }
    let generation = signals.request_generation();
    let scoped = signals.clone();
    signals.spawn_managed(&tokio::runtime::Handle::current(), async move {
        scoped
            .scope_request(generation, async move {
                let _ = sync_github_affinity_signals_bg(&db, &clean, None).await;
            })
            .await;
    });
}

/// ETag 感知的 GitHub 画像信号分页同步，仅在两个端点均成功时更新同步时间戳。
pub async fn sync_github_affinity_signals_bg(
    db_mutex: &Mutex<Database>,
    token: &str,
    api_base: Option<&str>,
) -> Result<usize, String> {
    struct AffinityFlight;
    let signals = crate::RuntimeSignals::scoped();
    let scope = crate::request_scope::CredentialKey::current(Some(token));
    if !scope.is_current() {
        return Err("登录会话已更改，忽略旧请求结果".into());
    }
    let key = (
        std::ptr::from_ref(db_mutex) as usize,
        scope.clone(),
        api_base.map(str::to_owned),
    );
    let Some(signals) = signals.as_ref() else {
        // A standalone database helper has no Core instance; do not borrow another owner's flight.
        return sync_affinity_once(db_mutex, token, api_base, &scope, None).await;
    };
    let table = signals
        .request_flights()
        .get::<AffinityFlight, _, Result<usize, String>>();
    let result = table
        .run(key, || {
            sync_affinity_once(db_mutex, token, api_base, &scope, Some(signals))
        })
        .await;
    if !scope.is_current() {
        return Err("登录会话已更改，忽略旧请求结果".into());
    }
    result.as_ref().clone()
}

async fn sync_affinity_once(
    db_mutex: &Mutex<Database>,
    token: &str,
    api_base: Option<&str>,
    scope: &crate::request_scope::CredentialKey,
    signals: Option<&crate::RuntimeSignals>,
) -> Result<usize, String> {
    let clean_token = token.trim();
    if clean_token.is_empty() {
        return Err("GitHub Token 为空，跳过画像同步".to_string());
    }
    let github_enabled = {
        let db = db_mutex.lock().map_err(|e| e.to_string())?;
        is_github_affinity_enabled(&db)
    };
    if !github_enabled {
        return Err("推荐偏好已关闭 GitHub 用户信息，未同步".to_string());
    }

    let starred_rels = [RepoRelation::Starred.as_str()];
    let owner_rels = [RepoRelation::Forked.as_str(), RepoRelation::Owned.as_str()];

    let client = crate::shared_http_client();
    let headers = crate::github::http::bearer_headers(Some(clean_token));
    let mut starred_headers = headers.clone();
    starred_headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static(STARRED_ACCEPT),
    );
    let now = crate::now_secs();
    let starred_ctx = PageFetchCtx {
        db_mutex,
        client: &client,
        headers: &starred_headers,
        api_base,
        now,
        time_source: SignalTimeSource::StarredAt,
    };
    let repos_ctx = PageFetchCtx {
        headers: &headers,
        time_source: SignalTimeSource::RepoActivity,
        ..starred_ctx
    };

    let (starred_res, repos_res) = tokio::join!(
        fetch_paginated_repo_signals(&starred_ctx, affinity_starred_page_endpoint, |_| {
            RepoRelation::Starred
        }),
        fetch_paginated_repo_signals(&repos_ctx, affinity_owner_repos_page_endpoint, |r| {
            if r.fork.unwrap_or(false) {
                RepoRelation::Forked
            } else {
                RepoRelation::Owned
            }
        })
    );

    let db = db_mutex.lock().map_err(|e| e.to_string())?;
    if !scope.is_current()
        || signals.is_some_and(|_| {
            let uncached = Mutex::new(None);
            crate::oauth::resolve_github_token(&db, &uncached).as_deref() != Some(clean_token)
        })
    {
        return Err("登录会话已更改，忽略旧请求结果".into());
    }

    let starred_ok = apply_paginated_signal_outcome(
        &db,
        &starred_rels,
        affinity_starred_page_endpoint,
        starred_res,
        now,
    );
    let repos_ok = apply_paginated_signal_outcome(
        &db,
        &owner_rels,
        affinity_owner_repos_page_endpoint,
        repos_res,
        now,
    );

    if !starred_ok && !repos_ok {
        return Err("GitHub 画像信号同步失败：无法获取 Star 或个人仓库列表".to_string());
    }

    if starred_ok {
        let _ = db.set_setting(SETTING_AFFINITY_STARRED_FORMAT_UPGRADED, "true");
    }
    if starred_ok && repos_ok {
        let _ = db.set_setting(SETTING_AFFINITY_GITHUB_SYNCED_AT, &now.to_string());
    }

    let final_count = db.get_user_repo_signals().map(|v| v.len()).unwrap_or(0);
    if let Some(signals) = signals {
        signals.notify_affinity_updated();
    }
    Ok(final_count)
}

struct CachedPageWrite {
    endpoint_url: String,
    etag: String,
    payload_json: String,
}

struct PaginatedSignalsResult {
    signals: Vec<UserRepoSignal>,
    any_fresh: bool,
    last_page: u32,
    fresh_pages: Vec<CachedPageWrite>,
    touched_pages: Vec<String>,
}

enum PaginatedFetchErr {
    Unauthorized,
    Failed,
}

pub(super) struct ParsedSignalPage {
    pub(super) signals: Vec<UserRepoSignal>,
    pub(super) raw_count: usize,
}

/// `/user/starred` 的媒体类型：响应元素包装为 `{ starred_at, repo }`，带真实标星时间。
pub const STARRED_ACCEPT: &str = "application/vnd.github.star+json";

/// 仓库信号的时间来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SignalTimeSource {
    /// 用户标星时间 `starred_at`。
    StarredAt,
    /// 仓库最近推送 `pushed_at`，其次 `updated_at`。
    RepoActivity,
}

/// Star 列表元素：`star+json` 包装格式或裸仓库（服务端忽略媒体类型或旧缓存载荷）。
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum StarredPageItem {
    Wrapped {
        #[serde(default)]
        starred_at: Option<String>,
        repo: GitHubRepoResponse,
    },
    Bare(GitHubRepoResponse),
}

pub(super) fn parse_rfc3339_secs(raw: Option<&str>) -> Option<i64> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|dt| dt.unix_timestamp())
}

/// 解析一页仓库信号；缺少可用时间时按分页全局序号回退，保持列表降序顺序。
pub(super) fn parse_repo_signals_page<F>(
    json_text: &str,
    now: i64,
    idx_offset: usize,
    time_source: SignalTimeSource,
    classify: &F,
) -> Option<ParsedSignalPage>
where
    F: Fn(&GitHubRepoResponse) -> RepoRelation,
{
    let items: Vec<StarredPageItem> = serde_json::from_str(json_text).ok()?;
    let raw_count = items.len();
    let signals = items
        .into_iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let (starred_at, r) = match item {
                StarredPageItem::Wrapped { starred_at, repo } => (starred_at, repo),
                StarredPageItem::Bare(repo) => (None, repo),
            };
            let full_name = crate::forge::canonical_app_id(r.full_name.as_deref()?)?;
            let relation = classify(&r).as_str().to_string();
            let real_ts = match time_source {
                SignalTimeSource::StarredAt => parse_rfc3339_secs(starred_at.as_deref()),
                SignalTimeSource::RepoActivity => parse_rfc3339_secs(r.pushed_at.as_deref())
                    .or_else(|| parse_rfc3339_secs(r.updated_at.as_deref())),
            };
            let global_idx = (idx_offset + i) as i64;
            let updated_at = real_ts.unwrap_or_else(|| now.saturating_sub(global_idx * 3600));
            Some(UserRepoSignal {
                full_name,
                relation,
                language: r.language.unwrap_or_default(),
                description: r.description.unwrap_or_default(),
                stars: r.stargazers_count.unwrap_or(0),
                forks: r.forks_count.unwrap_or(0),
                updated_at,
            })
        })
        .collect();
    Some(ParsedSignalPage { signals, raw_count })
}

/// Star 页缓存载荷有条目却不含 `starred_at` 时是旧格式。尚未以 `star+json` 完整同步过时
/// 跳过 ETag 重新拉取；同步过一次后即使服务端仍返回旧格式也照常发条件请求。
fn is_legacy_starred_payload(payload: &str) -> bool {
    payload.contains('{') && !payload.contains("\"starred_at\"")
}

/// 单个分页端点拉取的共享上下文。
#[derive(Clone, Copy)]
struct PageFetchCtx<'a> {
    db_mutex: &'a Mutex<Database>,
    client: &'a reqwest::Client,
    headers: &'a reqwest::header::HeaderMap,
    api_base: Option<&'a str>,
    now: i64,
    time_source: SignalTimeSource,
}

async fn fetch_paginated_repo_signals<E, F>(
    ctx: &PageFetchCtx<'_>,
    endpoint_for_page: E,
    classify: F,
) -> Result<PaginatedSignalsResult, PaginatedFetchErr>
where
    E: Fn(u32) -> String,
    F: Fn(&GitHubRepoResponse) -> RepoRelation,
{
    let now = ctx.now;
    let mut all_signals: Vec<UserRepoSignal> = Vec::new();
    let mut seen_keys: HashSet<(String, String)> = HashSet::new();
    let mut fresh_pages: Vec<CachedPageWrite> = Vec::new();
    let mut touched_pages: Vec<String> = Vec::new();
    let mut any_fresh = false;
    let mut last_page = 0u32;
    let mut idx_offset = 0usize;

    for page in 1..=AFFINITY_SYNC_MAX_PAGES {
        let ep = endpoint_for_page(page);
        let (cached_etag, cached_payload) = {
            let db = ctx.db_mutex.lock().map_err(|_| PaginatedFetchErr::Failed)?;
            let payload = db.get_cached_payload(&ep).ok().flatten();
            let legacy = ctx.time_source == SignalTimeSource::StarredAt
                && db
                    .get_setting(SETTING_AFFINITY_STARRED_FORMAT_UPGRADED)
                    .ok()
                    .flatten()
                    .is_none()
                && payload
                    .as_deref()
                    .map(is_legacy_starred_payload)
                    .unwrap_or(false);
            let etag = if payload.is_some() && !legacy {
                db.get_etag(&ep)
                    .ok()
                    .flatten()
                    .filter(|e| !e.trim().is_empty())
            } else {
                None
            };
            (etag, payload)
        };

        let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, ctx.headers);
        let (outcome, has_next) = crate::github::http::get_with_etag_with_link(
            ctx.client,
            &ep,
            ctx.api_base,
            ctx.headers,
            cached_etag.as_deref(),
        )
        .await;

        match outcome {
            EtagGetOutcome::Unauthorized => {
                auth_attempt.check_401(401, "op=affinity-sync");
                return Err(PaginatedFetchErr::Unauthorized);
            }
            EtagGetOutcome::Failed => {
                return Err(PaginatedFetchErr::Failed);
            }
            EtagGetOutcome::Fresh { text, etag } => {
                let Some(parsed) =
                    parse_repo_signals_page(&text, now, idx_offset, ctx.time_source, &classify)
                else {
                    return Err(PaginatedFetchErr::Failed);
                };
                idx_offset += parsed.raw_count;
                any_fresh = true;
                last_page = page;
                for sig in parsed.signals {
                    if seen_keys.insert((sig.full_name.clone(), sig.relation.clone())) {
                        all_signals.push(sig);
                    }
                }
                fresh_pages.push(CachedPageWrite {
                    endpoint_url: ep,
                    etag: etag.unwrap_or_default(),
                    payload_json: text,
                });
                if !has_next || parsed.raw_count == 0 {
                    break;
                }
            }
            EtagGetOutcome::NotModified => {
                let Some(payload) = cached_payload else {
                    return Err(PaginatedFetchErr::Failed);
                };
                let Some(parsed) =
                    parse_repo_signals_page(&payload, now, idx_offset, ctx.time_source, &classify)
                else {
                    return Err(PaginatedFetchErr::Failed);
                };
                idx_offset += parsed.raw_count;
                last_page = page;
                touched_pages.push(ep);
                for sig in parsed.signals {
                    if seen_keys.insert((sig.full_name.clone(), sig.relation.clone())) {
                        all_signals.push(sig);
                    }
                }
                let should_continue = has_next || parsed.raw_count >= GITHUB_STARRED_MAX_PAGE_SIZE;
                if !should_continue || parsed.raw_count == 0 {
                    break;
                }
            }
        }
    }

    Ok(PaginatedSignalsResult {
        signals: all_signals,
        any_fresh,
        last_page,
        fresh_pages,
        touched_pages,
    })
}

fn apply_paginated_signal_outcome<E>(
    db: &Database,
    relations: &[&str],
    endpoint_for_page: E,
    result: Result<PaginatedSignalsResult, PaginatedFetchErr>,
    now: i64,
) -> bool
where
    E: Fn(u32) -> String,
{
    let Ok(res) = result else {
        return false;
    };
    let has_existing = db.has_user_repo_signals_for_relations(relations);
    if res.any_fresh || !has_existing {
        let _ = db.replace_user_repo_signals_by_relations(relations, &res.signals);
    }
    // 分页 ETag 保存 / 保鲜 / 尾页清理合并为单事务提交；失败整体回滚，下次同步重试。
    let _ = db.with_immediate_transaction(|| {
        for page in &res.fresh_pages {
            db.save_etag(&page.endpoint_url, &page.etag, &page.payload_json, now)?;
        }
        for ep in &res.touched_pages {
            db.touch_etag(ep, now)?;
        }
        if res.last_page > 0 {
            for stale_page in (res.last_page + 1)..=AFFINITY_SYNC_MAX_PAGES {
                let stale_ep = endpoint_for_page(stale_page);
                if !db.has_etag_entry(&stale_ep)? {
                    break;
                }
                db.delete_etag(&stale_ep)?;
            }
        }
        Ok(())
    });
    true
}
