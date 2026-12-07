//! 搜索协同控制器：本地平替匹配、在线 GitHub 搜索、L1/L2 双层列表缓存水合与翻页锁。

use crate::app_runtime::{spawn_core_with, YeziGlobal};
use crate::i18n::{t, Locale};
use crate::stores::icon_store::{is_local_image_path, is_remote_http_url, AdmitIconHitArgs};
use crate::stores::{
    build_apps_by_id, build_search_list_db_key, classify_online_error, AppStore,
    SearchListIndexEnvelope, DEFAULT_ONLINE_PER_PAGE, SEARCH_LIST_FRESH_MS, SEARCH_LIST_TTL_MS,
};
use crate::theme::NoticeTone;
use gpui::{App, Entity};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

/// 本地结果每次展开的条数。
pub const SEARCH_LOCAL_PAGE: usize = 20;
/// 在线触底续拉冷却毫秒数。
pub const ONLINE_PULL_COOLDOWN_MS: u64 = 1000;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 仅当查询词命中商业平替列表且未命中应用自身名称时，返回对应平替目标名（ADR-0030）。
pub fn match_alternative_hint(app: &AppSummary, query: &str) -> Option<String> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() || app.core.alternatives.is_empty() {
        return None;
    }
    if app.core.name.to_ascii_lowercase().contains(&q) {
        return None;
    }
    app.core
        .alternatives
        .iter()
        .find(|alt| alt.to_lowercase().contains(&q))
        .cloned()
}

/// 为组装后的列表行预热 `IconStore`（跳过已落盘本地文件，批量防重入队远端 URL）。
pub fn queue_row_icons(app_store: &Entity<AppStore>, rows: &[AppSummary], cx: &mut App) {
    let Some(icon_store) = app_store.read(cx).icon_store() else {
        return;
    };
    let items: Vec<(String, String)> = rows
        .iter()
        .filter(|a| !a.core.icon.trim().is_empty())
        .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
        .collect();
    if items.is_empty() {
        return;
    }
    icon_store.update(cx, |ic, cx| {
        let mut remote: Vec<(&str, &str)> = Vec::new();
        for (id, icon) in &items {
            if is_remote_http_url(icon) {
                remote.push((id.as_str(), icon.as_str()));
            } else if is_local_image_path(Path::new(icon)) {
                ic.admit_icon_hit(
                    AdmitIconHitArgs::local(id.as_str(), PathBuf::from(icon)),
                    cx,
                );
            }
        }
        if !remote.is_empty() {
            ic.queue_assembled_row_icons(&remote, cx);
        }
    });
}

fn assemble_and_hydrate(store: &AppStore, incoming: Vec<AppSummary>) -> Vec<AppSummary> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(incoming.len());
    for row in incoming {
        let key = canonical_lookup_id(&row.core.id);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(store.enrich_cache.hydrate_row(row));
    }
    out
}

fn append_unique_rows(
    existing: &[AppSummary],
    incoming: &[AppSummary],
    store: &AppStore,
) -> Vec<AppSummary> {
    let mut seen: HashSet<String> = existing
        .iter()
        .map(|a| canonical_lookup_id(&a.core.id))
        .filter(|k| !k.is_empty())
        .collect();
    let mut out = existing.to_vec();
    for row in incoming {
        let key = canonical_lookup_id(&row.core.id);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(store.enrich_cache.hydrate_row(row.clone()));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn persist_search_page_to_stores(
    store: &mut AppStore,
    core: Option<&Arc<yezi_core::runtime::CoreRuntime>>,
    query: &str,
    page: u32,
    per_page: u32,
    rows: &[AppSummary],
    has_more: bool,
    has_private: bool,
    now: u64,
) {
    store.search.list_cache.write(
        query,
        page,
        per_page,
        rows,
        has_more,
        has_private,
        now,
        &mut store.enrich_cache,
    );
    if let Some(core) = core {
        let (cache_key, norm_query) = build_search_list_db_key(query, page, per_page);
        let ids: Vec<String> = rows
            .iter()
            .map(|r| canonical_lookup_id(&r.core.id))
            .filter(|id| !id.is_empty())
            .collect();
        if !norm_query.is_empty() && !ids.is_empty() {
            let env = SearchListIndexEnvelope {
                v: 2,
                ids,
                has_more,
            };
            if let Some(payload) = env.to_json() {
                let _ = core.catalog().save_search_list_cache(
                    &cache_key,
                    &norm_query,
                    &payload,
                    has_private,
                );
            }
        }
    }
}

/// 显式触发在线 GitHub 搜索（先查 L1/L2 缓存，未命中/过期/强刷再调 `search_apps_online`）。
pub fn trigger_online_search(app_store: &Entity<AppStore>, force_refresh: bool, cx: &mut App) {
    let now = now_ms();
    let (query, seq, search_id, l1_hit, icon_store_opt) = {
        let mut hit_opt = None;
        let (q, seq, sid, ic) = app_store.update(cx, |store, cx| {
            let q = store.catalog.search_query.trim().to_string();
            if q.is_empty() {
                return (String::new(), 0, String::new(), None);
            }
            if store.search.is_searching_online && store.search.online_query == q {
                return (String::new(), 0, String::new(), None);
            }
            store.search.list_cache.sweep_expired(now);
            let (seq, sid) = store.search.begin_online_search(&q, now);
            if !force_refresh {
                if let Some(hit) = store
                    .search
                    .list_cache
                    .read(&q, 1, DEFAULT_ONLINE_PER_PAGE, now)
                {
                    let assembled = assemble_and_hydrate(store, hit.rows.clone());
                    store.set_online_apps(assembled.clone(), cx);
                    store.search.online_search_performed = true;
                    store.search.online_page = 1;
                    store.search.online_has_more = hit.has_more;
                    hit_opt = Some((assembled, hit.is_fresh));
                }
            }
            let ic = store.icon_store();
            cx.notify();
            (q, seq, sid, ic)
        });
        (q, seq, sid, hit_opt, ic)
    };

    if query.is_empty() {
        return;
    }

    if let Some(ic) = &icon_store_opt {
        let sid_clone = search_id.clone();
        ic.update(cx, |s, _| {
            s.set_search_gate(Some(sid_clone), None);
        });
    }

    if let Some((cached_rows, is_fresh)) = l1_hit {
        queue_row_icons(app_store, &cached_rows, cx);
        app_store.update(cx, |s, cx| {
            s.lazy_backfill_platforms(&cached_rows, false, cx);
            if is_fresh {
                s.search.is_searching_online = false;
                cx.notify();
            }
        });
        if is_fresh {
            return;
        }
    }

    let Some(global) = YeziGlobal::try_global(cx) else {
        app_store.update(cx, |s, cx| {
            s.search.is_searching_online = false;
            s.search.online_search_performed = true;
            cx.notify();
        });
        return;
    };

    let core = Arc::clone(&global.core);
    let weak_store = app_store.downgrade();
    let (cache_key, _) = build_search_list_db_key(&query, 1, DEFAULT_ONLINE_PER_PAGE);
    let catalog_by_id = build_apps_by_id(&app_store.read(cx).catalog.full_merged_catalog_apps);
    let query_async = query.clone();

    spawn_core_with(
        cx,
        weak_store,
        async move {
            // 1. 尝试 L2 SQLite 缓存水合
            let mut l2_hydrated: Option<(Vec<AppSummary>, bool, bool, bool)> = None;
            if !force_refresh {
                if let Ok(Some(entry)) = core.catalog().get_search_list_cache(&cache_key) {
                    if let Some(env) = SearchListIndexEnvelope::parse(&entry.payload_json) {
                        let cached_ms = (entry.cached_at.max(0) as u64).saturating_mul(1000);
                        let elapsed = now_ms().saturating_sub(cached_ms);
                        let within_ttl = elapsed < SEARCH_LIST_TTL_MS;
                        let is_fresh = elapsed < SEARCH_LIST_FRESH_MS;
                        if within_ttl {
                            let mut rows: Vec<AppSummary> = Vec::new();
                            let mut missing_ids: Vec<String> = Vec::new();
                            for id in &env.ids {
                                if let Some(cat) = catalog_by_id.get(id) {
                                    rows.push(cat.clone());
                                } else {
                                    missing_ids.push(id.clone());
                                }
                            }
                            if !missing_ids.is_empty() {
                                if let Ok(cards) =
                                    core.detail().get_repo_cards_batch(missing_ids).await
                                {
                                    for card_opt in cards.into_iter().flatten() {
                                        rows.push(card_opt.summary);
                                    }
                                }
                            }
                            if !rows.is_empty() {
                                let complete = rows.len() == env.ids.len();
                                l2_hydrated = Some((
                                    rows,
                                    env.has_more,
                                    entry.has_private,
                                    is_fresh && complete,
                                ));
                            }
                        }
                    }
                }
            }

            if let Some((rows, has_more, has_private, true)) = l2_hydrated {
                return (
                    Some((rows, has_more, has_private)),
                    None::<Result<yezi_core::services::OnlineSearchResult, yezi_core::AppError>>,
                    core,
                );
            }

            let l2_pre = l2_hydrated.map(|(r, hm, hp, _)| (r, hm, hp));
            let net_res = core
                .catalog()
                .search_apps_online(
                    &query_async,
                    Some(&search_id),
                    Some(1),
                    Some(DEFAULT_ONLINE_PER_PAGE),
                    force_refresh,
                )
                .await;
            (l2_pre, Some(net_res), core)
        },
        move |store, (l2_pre, net_opt, core), cx| {
            if !store.search.is_seq_current(seq) {
                return;
            }

            if let Some((rows, has_more, has_private)) = l2_pre {
                let assembled = assemble_and_hydrate(store, rows);
                if !assembled.is_empty() {
                    let now_ts = now_ms();
                    store.search.list_cache.write(
                        &query,
                        1,
                        DEFAULT_ONLINE_PER_PAGE,
                        &assembled,
                        has_more,
                        has_private,
                        now_ts,
                        &mut store.enrich_cache,
                    );
                    store.set_online_apps(assembled.clone(), cx);
                    store.search.online_search_performed = true;
                    store.search.online_page = 1;
                    store.search.online_has_more = has_more;
                    store.lazy_backfill_platforms(&assembled, false, cx);
                    if let Some(entity) = AppStore::try_global(cx) {
                        queue_row_icons(&entity, &assembled, cx);
                    }
                }
            }

            let Some(net_res) = net_opt else {
                store.search.is_searching_online = false;
                cx.notify();
                return;
            };

            store.search.is_searching_online = false;
            store.search.online_search_performed = true;

            match net_res {
                Ok(res) => {
                    if !res.sid.trim().is_empty() {
                        store.search.settle_search_id(&res.sid);
                        if let Some(ic) = store.icon_store() {
                            let settled_sid = res.sid.clone();
                            ic.update(cx, |s, _| {
                                s.set_search_gate(Some(settled_sid), None);
                            });
                        }
                    }
                    if !res.private_ids.is_empty() {
                        store.enrich_cache.record_private_repos(&res.private_ids);
                    }
                    if !res.confirmed_other_ids.is_empty() {
                        let t = now_ms();
                        for cid in &res.confirmed_other_ids {
                            store.enrich_cache.mark_confirmed_other(cid, t);
                        }
                        store.confirm_platform_other_ids(&res.confirmed_other_ids, cx);
                    }
                    let has_private = !res.private_ids.is_empty();
                    let row_count = res.rows.len();
                    if row_count > 0 {
                        let assembled = assemble_and_hydrate(store, res.rows);
                        let has_more = row_count >= DEFAULT_ONLINE_PER_PAGE as usize;
                        store.set_online_apps(assembled.clone(), cx);
                        store.search.online_page = 1;
                        store.search.online_has_more = has_more;
                        store.search.online_error = None;
                        store.lazy_backfill_platforms(&assembled, force_refresh, cx);
                        if !res.is_stale {
                            persist_search_page_to_stores(
                                store,
                                Some(&core),
                                &query,
                                1,
                                DEFAULT_ONLINE_PER_PAGE,
                                &assembled,
                                has_more,
                                has_private,
                                now_ms(),
                            );
                        }
                        if let Some(entity) = AppStore::try_global(cx) {
                            queue_row_icons(&entity, &assembled, cx);
                        }
                    } else if store.catalog.online_apps.is_empty() {
                        store.search.online_has_more = false;
                        let msg = t(Locale::current(cx), "search.online_no_results").to_string();
                        store.emit_toast(msg, NoticeTone::Info, cx);
                    }
                }
                Err(err) => {
                    let kind = classify_online_error(&err.to_string());
                    store.search.online_error = Some(kind);
                    if store.catalog.online_apps.is_empty() {
                        let msg = t(Locale::current(cx), "search.online_failed").to_string();
                        store.emit_toast(msg, NoticeTone::Info, cx);
                    }
                }
            }
            cx.notify();
        },
    )
    .detach();
}

/// 在线结果翻页加载更多（带并发锁与 `search_seq` 防串页）。
pub fn load_more_online(app_store: &Entity<AppStore>, cx: &mut App) {
    let now = now_ms();
    let (query, next_page, seq, search_id, l1_hit) = {
        let mut hit_opt = None;
        let res = app_store.update(cx, |store, cx| {
            if store.search.is_searching_online
                || store.search.is_loading_online_more
                || !store.search.online_has_more
            {
                return None;
            }
            let q = if store.search.online_query.trim().is_empty() {
                store.catalog.search_query.trim().to_string()
            } else {
                store.search.online_query.trim().to_string()
            };
            if q.is_empty() {
                return None;
            }
            let next_p = store.search.online_page.saturating_add(1).max(2);
            let seq = store.search.search_seq;
            let sid = store.search.current_search_id.clone();

            store.search.list_cache.sweep_expired(now);
            if let Some(hit) =
                store
                    .search
                    .list_cache
                    .read(&q, next_p, DEFAULT_ONLINE_PER_PAGE, now)
            {
                let appended = append_unique_rows(&store.catalog.online_apps, &hit.rows, store);
                store.set_online_apps(appended.clone(), cx);
                store.search.online_page = next_p;
                store.search.online_has_more = hit.has_more;
                hit_opt = Some(appended);
            } else {
                store.search.is_loading_online_more = true;
                cx.notify();
            }
            Some((q, next_p, seq, sid))
        });
        let Some((q, np, seq, sid)) = res else {
            return;
        };
        (q, np, seq, sid, hit_opt)
    };

    if let Some(appended) = l1_hit {
        queue_row_icons(app_store, &appended, cx);
        app_store.update(cx, |s, cx| s.lazy_backfill_platforms(&appended, false, cx));
        return;
    }

    let Some(global) = YeziGlobal::try_global(cx) else {
        app_store.update(cx, |s, cx| {
            s.search.is_loading_online_more = false;
            cx.notify();
        });
        return;
    };

    let core = Arc::clone(&global.core);
    let weak_store = app_store.downgrade();
    let sid_opt = (!search_id.trim().is_empty()).then_some(search_id);
    let query_async = query.clone();

    spawn_core_with(
        cx,
        weak_store,
        async move {
            let res = core
                .catalog()
                .search_apps_online(
                    &query_async,
                    sid_opt.as_deref(),
                    Some(next_page),
                    Some(DEFAULT_ONLINE_PER_PAGE),
                    false,
                )
                .await;
            (res, core)
        },
        move |store, (res, core), cx| {
            if !store.search.is_seq_current(seq) {
                return;
            }
            store.search.is_loading_online_more = false;
            match res {
                Ok(page_res) => {
                    if !page_res.sid.trim().is_empty() {
                        store.search.settle_search_id(&page_res.sid);
                    }
                    if !page_res.private_ids.is_empty() {
                        store
                            .enrich_cache
                            .record_private_repos(&page_res.private_ids);
                    }
                    if !page_res.confirmed_other_ids.is_empty() {
                        let t = now_ms();
                        for cid in &page_res.confirmed_other_ids {
                            store.enrich_cache.mark_confirmed_other(cid, t);
                        }
                        store.confirm_platform_other_ids(&page_res.confirmed_other_ids, cx);
                    }
                    let has_private = !page_res.private_ids.is_empty();
                    let raw_len = page_res.rows.len();
                    if raw_len > 0 {
                        let appended =
                            append_unique_rows(&store.catalog.online_apps, &page_res.rows, store);
                        let has_more = raw_len >= DEFAULT_ONLINE_PER_PAGE as usize;
                        store.set_online_apps(appended.clone(), cx);
                        store.search.online_page = next_page;
                        store.search.online_has_more = has_more;
                        store.lazy_backfill_platforms(&appended, false, cx);
                        if !page_res.is_stale {
                            persist_search_page_to_stores(
                                store,
                                Some(&core),
                                &query,
                                next_page,
                                DEFAULT_ONLINE_PER_PAGE,
                                &page_res.rows,
                                has_more,
                                has_private,
                                now_ms(),
                            );
                        }
                        if let Some(entity) = AppStore::try_global(cx) {
                            queue_row_icons(&entity, &appended, cx);
                        }
                    } else {
                        store.search.online_has_more = false;
                    }
                }
                Err(err) => {
                    store.search.online_error = Some(classify_online_error(&err.to_string()));
                    let msg = t(Locale::current(cx), "search.online_failed").to_string();
                    store.emit_toast(msg, NoticeTone::Info, cx);
                }
            }
            cx.notify();
        },
    )
    .detach();
}
