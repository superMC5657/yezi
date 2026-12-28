//! 广场清单装载：无令牌条件同步、镜像回退与本地快照降级，以及卡片本地水合。

use super::{
    parse_manifest, parse_rfc3339_secs, partition_spotlight_and_recent, sanitize_manifest,
    validate_manifest_strict, LaunchpadEntry, LaunchpadFeedResponse, RawLaunchpadItem,
    RawLaunchpadManifest,
};
use crate::db::Database;
use crate::CatalogHost;
use std::sync::Mutex;

// ETag 只证明远端字节未变。与快照一同写入本地格式标记，避免在升级时
// 用丢失了未知字段的旧 DTO 响应 304。没有标记的快照仍可离线读取。
const SNAPSHOT_FORMAT: &str = r#"{"launchpad_snapshot":1}"#;

/// 清单装载结果（尚未分流与水合）。
#[derive(Debug)]
pub(crate) struct LaunchpadManifestLoad {
    pub manifest: RawLaunchpadManifest,
    pub cached_at: Option<i64>,
    pub is_stale: bool,
}

pub(super) fn with_db<T>(
    db: &Mutex<Database>,
    f: impl FnOnce(&mut Database) -> T,
) -> Result<T, String> {
    let mut guard = db.lock().map_err(|e| e.to_string())?;
    Ok(f(&mut guard))
}

fn parse_snapshot(payload: &str) -> Option<RawLaunchpadManifest> {
    parse_manifest(payload).ok().map(sanitize_manifest)
}

/// 读取本地广场快照（已规整）。
pub(crate) fn snapshot_manifest(db: &Database, source_url: &str) -> Option<RawLaunchpadManifest> {
    snapshot(db, source_url).map(|(manifest, _)| manifest)
}

fn snapshot(db: &Database, source_url: &str) -> Option<(RawLaunchpadManifest, i64)> {
    db.get_launchpad_feed_cache(source_url)
        .ok()
        .flatten()
        .and_then(|(payload, at)| parse_snapshot(&payload).map(|manifest| (manifest, at)))
}

/// 本地广场快照中该规范标识对应的条目。
pub(crate) fn snapshot_item(
    db: &Database,
    source_url: &str,
    canonical_id: &str,
) -> Option<RawLaunchpadItem> {
    snapshot_manifest(db, source_url)?
        .items
        .into_iter()
        .find(|item| item.id.eq_ignore_ascii_case(canonical_id))
}

/// 清单解析与镜像严格校验（UTF-8 + JSON 结构，仅镜像通道追加严格规范校验）。
fn parse_and_validate_manifest(
    body: Vec<u8>,
    source: crate::forge::http::ManifestSource,
) -> Result<RawLaunchpadManifest, String> {
    let text = String::from_utf8(body).map_err(|_| "广场清单不是合法 UTF-8".to_string())?;
    let manifest = parse_manifest(&text)?;
    if source == crate::forge::http::ManifestSource::Mirror {
        validate_manifest_strict(&manifest)?;
    }
    Ok(manifest)
}

/// 拉取并落盘广场清单（ETag 条件请求；首跳可重试失败经镜像回退一次；失败回退本地快照并置 `is_stale`）。
pub(crate) async fn load_launchpad_manifest(
    db: &Mutex<Database>,
    client: &reqwest::Client,
    url: &str,
    mirror_prefix: Option<&str>,
    force_refresh: bool,
) -> Result<LaunchpadManifestLoad, String> {
    let (request, candidate) = with_db(db, |db| {
        let request = db.begin_launchpad_feed_request(url);
        let conditional = crate::github::refresh::Resource::Launchpad
            .mode(force_refresh)
            .allow_etag();
        let candidate = if conditional {
            db.get_etag_and_payload(url)
                .ok()
                .flatten()
                .filter(|(_, format)| format == SNAPSHOT_FORMAT)
                .and_then(|(etag, _)| {
                    db.get_launchpad_feed_cache(url)
                        .ok()
                        .flatten()
                        .map(|(payload, _)| (etag, payload))
                })
        } else {
            None
        };
        (request, candidate)
    })?;
    let validated = candidate
        .and_then(|(etag, payload)| parse_snapshot(&payload).map(|manifest| (etag, manifest)));

    // 请求在途时，快照可能被其他读取更新、撤回或清理。回退只能使用当前有效版本。
    let current = |is_stale, reason: String| {
        let (manifest, at) = with_db(db, |db| snapshot(db, url))?.ok_or(reason)?;
        Ok(LaunchpadManifestLoad {
            manifest,
            cached_at: Some(at),
            is_stale,
        })
    };
    let fallback = |reason: String| -> Result<LaunchpadManifestLoad, String> {
        log::warn!(target: "launchpad", "feed degraded: {}", crate::log_support::short_reason(&reason));
        current(true, reason)
    };

    let fetched = match crate::forge::http::fetch_manifest_with_mirror_fallback(
        client,
        crate::forge::http::ManifestRequest {
            url,
            cached_etag: validated.as_ref().map(|(etag, _)| etag.as_str()),
            mirror_prefix,
            max_bytes: crate::db::launchpad::LAUNCHPAD_FEED_CACHE_MAX_BYTES,
            label: "广场清单",
        },
        parse_and_validate_manifest,
    )
    .await
    {
        Ok(f) => f,
        Err(e) => return fallback(e),
    };

    let Some(raw_manifest) = fetched.payload else {
        let Some((etag, manifest)) = validated else {
            return fallback("未发条件请求却返回 304".to_string());
        };
        let touched = with_db(db, |db| {
            db.commit_launchpad_feed_request(request, |db, url| {
                let matches = db
                    .get_etag_and_payload(url)?
                    .is_some_and(|(tag, format)| tag == etag && format == SNAPSHOT_FORMAT);
                if !matches || !db.touch_launchpad_feed_cache(url)? {
                    return Ok(false);
                }
                db.touch_etag(url, crate::now_secs())?;
                Ok(true)
            })
        })?;
        return match touched {
            Ok(true) => Ok(LaunchpadManifestLoad {
                manifest,
                cached_at: Some(crate::now_secs()),
                is_stale: false,
            }),
            Ok(false) => current(false, "304 但本地无可用广场快照".to_string()),
            Err(e) => fallback(format!("广场快照续期失败: {e}")),
        };
    };

    let manifest = sanitize_manifest(raw_manifest);
    let payload = match serde_json::to_string(&manifest) {
        Ok(p) => p,
        Err(e) => return fallback(e.to_string()),
    };
    let now = crate::now_secs();
    let etag = fetched.etag.filter(|_| !fetched.via_mirror);
    let saved = with_db(db, |db| {
        db.commit_launchpad_feed_request(request, |db, url| {
            db.save_launchpad_feed_cache(url, &payload)?;
            match etag.as_deref() {
                Some(et) => db.save_etag(url, et, SNAPSHOT_FORMAT, now)?,
                None => db.delete_etag(url)?,
            }
            Ok(true)
        })
    })?;
    match saved {
        Ok(true) => {}
        Ok(false) => return current(false, "广场快照已失效".to_string()),
        Err(e) => return fallback(format!("广场快照落盘失败: {e}")),
    }
    Ok(LaunchpadManifestLoad {
        manifest,
        cached_at: Some(now),
        is_stale: false,
    })
}

/// 仅叠加讨论、收录与 Star 状态，图标和平台保留清单原值。
pub(crate) fn hydrate_entries(
    db: &Database,
    catalog: &crate::github::CatalogService,
    entries: &mut [LaunchpadEntry],
    logged_in: bool,
    manifest_generated_secs: i64,
) {
    let disc_keys: Vec<(String, u64)> = entries
        .iter()
        .filter_map(|e| {
            crate::db::launchpad::discussion_state_key(&e.discussion_repo, e.discussion_number)
        })
        .collect();
    let disc_states = db
        .get_launchpad_discussion_states_batch(&disc_keys)
        .unwrap_or_default();

    for entry in entries.iter_mut() {
        entry.viewer_has_upvoted = false;
        let Some(st) = crate::db::launchpad::discussion_state_key(
            &entry.discussion_repo,
            entry.discussion_number,
        )
        .and_then(|key| disc_states.get(&key)) else {
            continue;
        };
        if entry.discussion_node_id.is_none() && !st.node_id.is_empty() {
            entry.discussion_node_id = Some(st.node_id.clone());
        }
        if st.synced_at >= manifest_generated_secs {
            entry.discussion_upvotes = st.upvote_count;
            entry.discussion_comments_count = st.comments_count;
        }
        if st.repo_synced_at >= manifest_generated_secs {
            if let Some(stars) = st.stars {
                entry.summary.core.stars = stars;
            }
            if let Some(forks) = st.forks {
                entry.summary.core.forks = forks;
            }
            if let Some(ver) = &st.latest_version {
                entry.summary.core.latest_version = ver.clone();
            }
        }
        entry.viewer_has_upvoted = logged_in && st.viewer_has_upvoted.unwrap_or(false);
    }

    let staged: Vec<crate::db::RepoCardUpsert> = entries
        .iter()
        .filter(|e| !catalog.is_cataloged(&e.summary.core.id))
        .map(|e| crate::db::RepoCardUpsert {
            summary: e.summary.clone(),
            confirmed_other: false,
            is_private: Some(false),
        })
        .collect();
    if !staged.is_empty() {
        if let Err(e) = db.upsert_repo_cards_batch(&staged) {
            log::debug!(target: "launchpad", "repo_card_cache upsert failed: {}", e);
        }
    }

    for entry in entries.iter_mut() {
        catalog.stamp_summary(&mut entry.summary);
        let core = &mut entry.summary.core;
        let is_github = core.forge.as_deref().unwrap_or("github") == "github";
        entry.viewer_has_starred =
            logged_in && is_github && db.is_starred(&core.owner, &core.repo).unwrap_or(false);
    }
}

/// 读取广场清单并合并互动状态。
pub async fn load_feed(
    state: &dyn CatalogHost,
    force_refresh: bool,
) -> Result<LaunchpadFeedResponse, String> {
    let cfg = &crate::config::get_project_config().launchpad;
    let url = cfg.default_source_url.trim();
    // 仅当启用了非 direct 加速镜像时，首跳可重试失败才经镜像回退一次。
    let mirror_prefix = state
        .mirror()
        .lock()
        .ok()
        .and_then(|m| m.active_mirror_prefix());
    load_feed_from(
        state,
        &crate::forge::http::manifest_client(),
        url,
        mirror_prefix,
        force_refresh,
    )
    .await
}

pub(super) async fn load_feed_from(
    state: &dyn CatalogHost,
    client: &reqwest::Client,
    url: &str,
    mirror_prefix: Option<String>,
    force_refresh: bool,
) -> Result<LaunchpadFeedResponse, String> {
    struct FeedFlight;
    let auth = crate::RequestCredential::github(state).map_err(|e| e.to_string())?;
    let key = (
        url.to_owned(),
        mirror_prefix.clone(),
        force_refresh,
        auth.key(),
        state.catalog().projection_version(),
    );
    let table = state
        .signals()
        .request_flights()
        .get::<FeedFlight, _, Result<LaunchpadFeedResponse, String>>();
    auth.scope(state.signals(), async {
        let result = table
            .run(key, || {
                load_feed_once(
                    state,
                    client,
                    force_refresh,
                    url,
                    mirror_prefix.as_deref(),
                    &auth,
                )
            })
            .await;
        auth.check_current(state)?;
        result.as_ref().clone()
    })
    .await
}

async fn load_feed_once(
    state: &dyn CatalogHost,
    client: &reqwest::Client,
    force_refresh: bool,
    url: &str,
    mirror_prefix: Option<&str>,
    auth: &crate::RequestCredential,
) -> Result<LaunchpadFeedResponse, String> {
    let cfg = &crate::config::get_project_config().launchpad;
    let load =
        load_launchpad_manifest(state.db_handle(), client, url, mirror_prefix, force_refresh)
            .await?;

    let manifest_ts = load
        .manifest
        .generated_at
        .as_deref()
        .and_then(parse_rfc3339_secs)
        .unwrap_or(0);
    let (mut spotlight, mut items) =
        partition_spotlight_and_recent(&load.manifest, crate::now_secs());
    let logged_in = auth.token().is_some();
    {
        let db = state.db()?;
        auth.check(state, &db)?;
        for entries in [&mut spotlight, &mut items] {
            hydrate_entries(&db, state.catalog(), entries, logged_in, manifest_ts);
        }
    }

    let discussions_repo = load
        .manifest
        .discussions_repo
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(cfg.discussions_repo.as_str())
        .to_string();
    Ok(LaunchpadFeedResponse {
        spotlight,
        items,
        discussions_repo,
        submit_issue_url: cfg.submit_issue_url.clone(),
        submit_web_url: cfg.submit_web_url.clone(),
        generated_at: load.manifest.generated_at.clone(),
        cached_at: load.cached_at,
        is_stale: load.is_stale,
    })
}
