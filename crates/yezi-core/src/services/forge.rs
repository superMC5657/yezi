use crate::models::{DeveloperProfile, StarredFeedCacheEntry, StarredPageResult};
use crate::AppState;

/// 开发者主页：通过 ETag 条件请求拉取用户信息与仓库列表并更新缓存。
pub async fn get_developer_profile(
    state: &AppState,
    developer: String,
) -> crate::AppResult<DeveloperProfile> {
    let auth = yezi_catalog::RequestCredential::github(state)?;
    let dev = crate::github::validate_github_username(&developer)?;
    let user_key = crate::github::CatalogService::dev_user_endpoint(dev);
    let repos_key = crate::github::CatalogService::dev_repos_endpoint(dev);
    let (user_cache, repos_cache) = {
        let db = state.db()?;
        let read = |endpoint: &str| {
            let payload = db
                .get_cached_payload(endpoint)
                .ok()
                .flatten()
                .filter(|p| !p.trim().is_empty());
            // 无载荷可恢复时不发条件请求，避免 304 后无数据可用。
            let etag = payload
                .as_ref()
                .and_then(|_| db.get_etag(endpoint).ok().flatten());
            crate::github::developer_profile::CachedEtagPayload { etag, payload }
        };
        (read(&user_key), read(&repos_key))
    };
    let fetched = auth
        .scope(
            &state.signals,
            state.catalog.fetch_developer_profile_with_cache(
                dev,
                auth.token(),
                user_cache,
                repos_cache,
                None,
            ),
        )
        .await?;
    let db = state.db()?;
    auth.check(state, &db)?;
    let now = crate::now_secs();
    for w in &fetched.etag_writes {
        let _ = db.save_etag(&w.url, &w.etag, &w.payload, w.timestamp);
    }
    for endpoint in &fetched.touched {
        let _ = db.touch_etag(endpoint, now);
    }
    Ok(fetched.profile)
}

/// Star 列表按 Star 时间倒序。登录后按游标查询，匿名使用 ETag，失败回退标记为过期。
pub async fn list_github_starred(
    state: &AppState,
    username: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
    force_refresh: bool,
) -> crate::AppResult<StarredPageResult> {
    state
        .scope(
            crate::github::metrics::Scene::Starred.track(list_github_starred_inner(
                state,
                username,
                page,
                per_page,
                force_refresh,
            )),
        )
        .await
}

async fn list_github_starred_inner(
    state: &AppState,
    username: Option<String>,
    page: Option<u32>,
    per_page: Option<u32>,
    force_refresh: bool,
) -> crate::AppResult<StarredPageResult> {
    let start = std::time::Instant::now();
    let auth = yezi_catalog::RequestCredential::github(state)?;
    let token = auth.token().map(str::to_owned);
    let page = page.unwrap_or(1).max(1);
    let per_page = per_page.unwrap_or(20);
    let url = crate::github::developer_starred::starred_url_for_token(
        username.as_deref(),
        token.as_deref(),
        page,
        per_page,
    )?;
    let (cached_etag, cached_payload) = {
        let db = state.db()?;
        (
            if token.is_none()
                && crate::github::refresh::Resource::Starred
                    .mode(force_refresh)
                    .allow_etag()
            {
                db.get_etag(&url).ok().flatten()
            } else {
                None
            },
            db.get_cached_payload(&url).ok().flatten(),
        )
    };
    let is_self_query = username
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .is_none();
    let request = state.catalog.fetch_starred_page_diag(
        username.as_deref(),
        token.as_deref(),
        page,
        per_page,
        cached_etag.as_deref(),
        cached_payload.as_deref(),
        None,
    );
    let fetched = match auth.scope(&state.signals, request).await {
        Ok(out) => out,
        Err((err, recoverable)) => {
            let affinity_fallback = if is_self_query && recoverable {
                state.db().ok().and_then(|db| {
                    crate::github::developer_starred::slice_self_starred_from_affinity_cache(
                        &db, page, per_page,
                    )
                })
            } else {
                None
            };
            match affinity_fallback {
                Some(fallback_page) => crate::github::developer_starred::StarredFetchOutcome {
                    page: fallback_page,
                    generation: Default::default(),
                    etag_write: None,
                    touched_url: None,
                    is_stale: Some(true),
                },
                None => return Err(err.into()),
            }
        }
    };
    let not_modified = fetched.touched_url.is_some();
    let persist_cards = fetched.is_stale != Some(true);
    let etag_write = fetched.etag_write;
    let touched_url = fetched.touched_url;
    let repo_seeds: Vec<(String, String)> = if persist_cards {
        fetched
            .page
            .repos
            .iter()
            .filter(|r| !state.catalog.is_cataloged(&r.coord.id))
            .map(|r| {
                (
                    crate::github::github_repo_endpoint(&r.coord.owner, &r.coord.repo),
                    r.payload.clone(),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    let cards = crate::repositories::card_hydrator::cards_from_repo_payloads_offloaded(
        state,
        &auth,
        fetched.generation,
        fetched.page.repos,
        persist_cards,
        move |db| {
            let now = crate::now_secs();
            if let Some((u, etag, text)) = &etag_write {
                let _ = db.save_etag(u, etag, text, now);
            }
            if let Some(u) = &touched_url {
                let _ = db.touch_etag(u, now);
            }
            if !repo_seeds.is_empty() {
                let _ = db.seed_repo_payloads_batch(&repo_seeds, now);
            }
        },
    )
    .await?;
    let rows = cards.rows;
    auth.scope(&state.signals, async {
        crate::icons::spawn_starred_icon_stream(
            state,
            state.events.as_ref(),
            cards.need_icon,
            token,
            page == 1,
        );
    })
    .await;
    auth.check_current(state)?;
    if fetched.is_stale == Some(true) {
        crate::github::metrics::Scene::Starred.record(crate::github::metrics::Sample::Stale);
        let mut ev =
            crate::z_log::WideEvent::new("detail", "starred page stale").with_started(start);
        ev.field("page", page).dev("force", force_refresh);
        ev.warn();
    } else {
        let mut ev = crate::z_log::WideEvent::new("detail", "starred page ok").with_started(start);
        ev.field("page", page)
            .field("rows", rows.len())
            .dev("not_modified", not_modified)
            .dev("force", force_refresh);
        ev.emit(log::Level::Debug);
    }
    Ok(StarredPageResult {
        rows,
        has_more: fetched.page.has_more,
        is_stale: fetched.is_stale,
        confirmed_other_ids: cards.confirmed_other_ids,
        private_ids: cards.private_ids,
    })
}

// 异步写队列可能在退出或切换账号后才获得数据库锁。
fn owns_starred_snapshot(db: &crate::db::Database, key: &str) -> crate::AppResult<bool> {
    let Some(login) = key.trim().strip_prefix("@me:") else {
        return Ok(true);
    };
    let (user, authenticated) = crate::oauth::read_oauth_user_snapshot(db)?;
    Ok(authenticated && user.is_some_and(|u| !u.is_expired && u.login.eq_ignore_ascii_case(login)))
}

/// 读取 Star 同步快照：`cache_key` 经 trim，空返回 `None`；新鲜度由 UI 判定。
pub fn get_starred_feed_cache(
    state: &AppState,
    cache_key: String,
) -> crate::AppResult<Option<StarredFeedCacheEntry>> {
    let db = state.db()?;
    if !owns_starred_snapshot(&db, &cache_key)? {
        return Ok(None);
    }
    Ok(db
        .get_starred_feed_cache(&cache_key)?
        .map(|(payload_json, cached_at)| StarredFeedCacheEntry {
            payload_json,
            cached_at,
        }))
}

/// 保存 Star 同步快照：键、范围与载荷经 trim，空串跳过；单条超过 64 KiB 拒绝。
pub fn save_starred_feed_cache(
    state: &AppState,
    cache_key: String,
    owner_scope: String,
    payload_json: String,
) -> crate::AppResult<()> {
    let db = state.db()?;
    if !owns_starred_snapshot(&db, &cache_key)? {
        return Ok(());
    }
    Ok(db.save_starred_feed_cache(&cache_key, &owner_scope, &payload_json)?)
}

#[cfg(test)]
#[test]
fn private_starred_snapshot_requires_the_current_login() {
    let db = crate::db::Database::open_in_memory().unwrap();
    assert!(owns_starred_snapshot(&db, "user:alice").unwrap());
    assert!(!owns_starred_snapshot(&db, "@me:alice").unwrap());
    let user = crate::oauth::OAuthUser {
        login: "Alice".into(),
        avatar_url: String::new(),
        has_list_scope: true,
        has_org_scope: false,
        is_expired: false,
    };
    crate::oauth::save_oauth_session(&db, "synthetic", Some(&user)).unwrap();
    assert!(owns_starred_snapshot(&db, "@me:alice").unwrap());
    assert!(!owns_starred_snapshot(&db, "@me:bob").unwrap());
    db.remove_setting(crate::oauth::SETTING_OAUTH_TOKEN)
        .unwrap();
    assert!(!owns_starred_snapshot(&db, "@me:alice").unwrap());
}
