//! 搜索协同控制器：本地平替匹配、在线 GitHub 搜索、L1/L2 双层列表缓存水合与翻页锁。

use crate::app_runtime::{spawn_core_with, YeziGlobal};
use crate::stores::icon_store::{is_local_image_path, is_remote_http_url, AdmitIconHitArgs};
use crate::stores::IconStore;
use crate::stores::{
    build_apps_by_id, build_search_list_db_key, classify_online_error, AppStore,
    SearchListIndexEnvelope, DEFAULT_ONLINE_PER_PAGE, SEARCH_LIST_FRESH_MS, SEARCH_LIST_TTL_MS,
};
use gpui::{App, Context, Entity, WeakEntity};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;
use yezi_core::runtime::CoreRuntime;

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
    let icon_store = app_store.read(cx).icon_store();
    queue_rows_into(icon_store.as_ref(), rows, cx);
}

/// 与 [`queue_row_icons`] 相同，但直接接收 `IconStore` 句柄，可在持有 `&mut AppStore` 的回调内调用
/// （避免对正在更新的 `Entity<AppStore>` 重入读取）。
fn queue_rows_into(icon_store: Option<&Entity<IconStore>>, rows: &[AppSummary], cx: &mut App) {
    let Some(icon_store) = icon_store else {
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

/// 将已组装的行预热到 `IconStore`（在 `AppStore` 更新回调内使用）。
fn queue_store_rows(store: &AppStore, rows: &[AppSummary], cx: &mut Context<AppStore>) {
    let icon_store = store.icon_store();
    queue_rows_into(icon_store.as_ref(), rows, cx);
}

/// 将搜索通道门控切到服务端落定的 `search_id`（翻页与首屏共用）。
fn sync_icon_search_gate(store: &AppStore, sid: &str, cx: &mut Context<AppStore>) {
    if sid.trim().is_empty() {
        return;
    }
    if let Some(ic) = store.icon_store() {
        let sid = sid.to_string();
        ic.update(cx, |s, _| s.set_search_gate(Some(sid), None));
    }
}

/// L2 SQLite 列表索引水合结果。
struct L2Page {
    rows: Vec<AppSummary>,
    has_more: bool,
    has_private: bool,
    /// 未过 `SEARCH_LIST_FRESH_MS` 且全部 ID 都已水合，可直接视为最终结果。
    fresh_complete: bool,
}

/// 读取 L2 列表索引并按索引中的原始顺序水合行（目录优先，缺失项批量拉取卡片）。
async fn read_l2_page(
    core: &Arc<CoreRuntime>,
    cache_key: &str,
    catalog_by_id: &HashMap<String, AppSummary>,
) -> Option<L2Page> {
    let entry = core.catalog().get_search_list_cache(cache_key).ok()??;
    let env = SearchListIndexEnvelope::parse(&entry.payload_json)?;
    let cached_ms = (entry.cached_at.max(0) as u64).saturating_mul(1000);
    let elapsed = now_ms().saturating_sub(cached_ms);
    if elapsed >= SEARCH_LIST_TTL_MS {
        return None;
    }
    let missing_ids: Vec<String> = env
        .ids
        .iter()
        .filter(|id| !catalog_by_id.contains_key(&canonical_lookup_id(id)))
        .cloned()
        .collect();
    let mut fetched: HashMap<String, AppSummary> = HashMap::new();
    if !missing_ids.is_empty() {
        if let Ok(cards) = core.detail().get_repo_cards_batch(missing_ids).await {
            for card in cards.into_iter().flatten() {
                let key = canonical_lookup_id(&card.summary.core.id);
                fetched.insert(key, card.summary);
            }
        }
    }
    let rows: Vec<AppSummary> = env
        .ids
        .iter()
        .filter_map(|id| {
            let key = canonical_lookup_id(id);
            catalog_by_id
                .get(&key)
                .cloned()
                .or_else(|| fetched.remove(&key))
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let complete = rows.len() == env.ids.len();
    Some(L2Page {
        rows,
        has_more: env.has_more,
        has_private: entry.has_private,
        fresh_complete: elapsed < SEARCH_LIST_FRESH_MS && complete,
    })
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
    core: Option<&Arc<CoreRuntime>>,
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

/// 显式触发在线 GitHub 搜索：L1 内存缓存命中立即绘制，否则查 L2 SQLite 索引做 SWR 预绘，
/// 未命中/过期/强刷时再调 `search_apps_online` 重新校验。
pub fn trigger_online_search(app_store: &Entity<AppStore>, force_refresh: bool, cx: &mut App) {
    let now = now_ms();
    let mut l1_hit: Option<(Vec<AppSummary>, bool)> = None;
    let (query, seq, search_id, icon_store) = app_store.update(cx, |store, cx| {
        let q = store.catalog.search_query.trim().to_string();
        if q.is_empty() || (store.search.is_searching_online && store.search.online_query == q) {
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
                l1_hit = Some((assembled, hit.is_fresh));
            }
        }
        cx.notify();
        (q, seq, sid, store.icon_store())
    });

    if query.is_empty() {
        return;
    }

    if let Some(ic) = &icon_store {
        let sid = search_id.clone();
        ic.update(cx, |s, _| s.set_search_gate(Some(sid), None));
    }

    let l1_painted = l1_hit.is_some();
    if let Some((cached_rows, is_fresh)) = l1_hit {
        queue_rows_into(icon_store.as_ref(), &cached_rows, cx);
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

    if YeziGlobal::try_global(cx).is_none() {
        app_store.update(cx, |s, cx| {
            s.search.is_searching_online = false;
            s.search.online_search_performed = true;
            cx.notify();
        });
        return;
    }

    let req = OnlineRequest {
        query,
        seq,
        search_id,
        force_refresh,
    };

    if force_refresh || l1_painted {
        spawn_online_first_page(req, app_store.downgrade(), cx);
        return;
    }

    let core = Arc::clone(&YeziGlobal::global(cx).core);
    let (cache_key, _) = build_search_list_db_key(&req.query, 1, DEFAULT_ONLINE_PER_PAGE);
    let catalog_by_id = build_apps_by_id(&app_store.read(cx).catalog.full_merged_catalog_apps);
    spawn_core_with(
        cx,
        app_store.downgrade(),
        async move { read_l2_page(&core, &cache_key, &catalog_by_id).await },
        move |store, l2, cx| {
            if !store.search.is_seq_current(req.seq) {
                return;
            }
            if let Some(page) = l2 {
                let assembled = assemble_and_hydrate(store, page.rows);
                if !assembled.is_empty() {
                    store.search.list_cache.write(
                        &req.query,
                        1,
                        DEFAULT_ONLINE_PER_PAGE,
                        &assembled,
                        page.has_more,
                        page.has_private,
                        now_ms(),
                        &mut store.enrich_cache,
                    );
                    store.set_online_apps(assembled.clone(), cx);
                    store.search.online_search_performed = true;
                    store.search.online_page = 1;
                    store.search.online_has_more = page.has_more;
                    store.lazy_backfill_platforms(&assembled, false, cx);
                    queue_store_rows(store, &assembled, cx);
                    if page.fresh_complete {
                        store.search.is_searching_online = false;
                        cx.notify();
                        return;
                    }
                }
            }
            cx.notify();
            spawn_online_first_page(req, cx.weak_entity(), cx);
        },
    )
    .detach();
}

/// 一次在线首屏请求的世代快照。
struct OnlineRequest {
    query: String,
    seq: u64,
    search_id: String,
    force_refresh: bool,
}

/// 调 `search_apps_online` 拉取首屏，结果整体替换（SWR 预绘的行被重新校验结果覆盖）。
fn spawn_online_first_page(req: OnlineRequest, weak_store: WeakEntity<AppStore>, cx: &App) {
    let core = Arc::clone(&YeziGlobal::global(cx).core);
    let query_async = req.query.clone();
    let sid_async = req.search_id.clone();
    let force_refresh = req.force_refresh;
    spawn_core_with(
        cx,
        weak_store,
        async move {
            let res = core
                .catalog()
                .search_apps_online(
                    &query_async,
                    Some(&sid_async),
                    Some(1),
                    Some(DEFAULT_ONLINE_PER_PAGE),
                    force_refresh,
                )
                .await;
            (res, core)
        },
        move |store, (net_res, core), cx| {
            if !store.search.is_seq_current(req.seq) {
                return;
            }
            store.search.is_searching_online = false;
            store.search.online_search_performed = true;
            match net_res {
                Ok(res) => {
                    store.search.online_error = None;
                    if !res.sid.trim().is_empty() {
                        store.search.settle_search_id(&res.sid);
                        sync_icon_search_gate(store, &res.sid, cx);
                    }
                    apply_page_side_effects(store, &res.private_ids, &res.confirmed_other_ids, cx);
                    let has_private = !res.private_ids.is_empty();
                    let row_count = res.rows.len();
                    let has_more = row_count >= DEFAULT_ONLINE_PER_PAGE as usize;
                    let assembled = assemble_and_hydrate(store, res.rows);
                    store.set_online_apps(assembled.clone(), cx);
                    store.search.online_page = 1;
                    store.search.online_has_more = has_more && !assembled.is_empty();
                    if !assembled.is_empty() {
                        store.lazy_backfill_platforms(&assembled, req.force_refresh, cx);
                        if !res.is_stale {
                            persist_search_page_to_stores(
                                store,
                                Some(&core),
                                &req.query,
                                1,
                                DEFAULT_ONLINE_PER_PAGE,
                                &assembled,
                                has_more,
                                has_private,
                                now_ms(),
                            );
                        }
                        queue_store_rows(store, &assembled, cx);
                    }
                }
                Err(err) => {
                    // 页面 `StatusBanner` 承担错误呈现（含限流登录/重试动作），不再叠加全局 Toast。
                    store.search.online_error = Some(classify_online_error(&err.to_string()));
                }
            }
            cx.notify();
        },
    )
    .detach();
}

/// 记录私有仓库与已确认「其他平台」ID（首屏与翻页共用）。
fn apply_page_side_effects(
    store: &mut AppStore,
    private_ids: &[String],
    confirmed_other_ids: &[String],
    cx: &mut Context<AppStore>,
) {
    if !private_ids.is_empty() {
        store.enrich_cache.record_private_repos(private_ids);
    }
    if !confirmed_other_ids.is_empty() {
        let t = now_ms();
        for cid in confirmed_other_ids {
            store.enrich_cache.mark_confirmed_other(cid, t);
        }
        store.confirm_platform_other_ids(confirmed_other_ids, cx);
    }
}

/// 在线结果翻页加载更多（带并发锁与 `search_seq` 防串页）：L1 → L2 → 网络，网络失败时回退过期 L2。
pub fn load_more_online(app_store: &Entity<AppStore>, cx: &mut App) {
    let now = now_ms();
    let mut l1_hit: Option<Vec<AppSummary>> = None;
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
        if let Some(hit) = store
            .search
            .list_cache
            .read(&q, next_p, DEFAULT_ONLINE_PER_PAGE, now)
        {
            let appended = append_unique_rows(&store.catalog.online_apps, &hit.rows, store);
            store.set_online_apps(appended.clone(), cx);
            store.search.online_page = next_p;
            store.search.online_has_more = hit.has_more;
            l1_hit = Some(appended);
        } else {
            store.search.is_loading_online_more = true;
            cx.notify();
        }
        Some((q, next_p, seq, sid, store.icon_store()))
    });
    let Some((query, next_page, seq, search_id, icon_store)) = res else {
        return;
    };

    if let Some(appended) = l1_hit {
        queue_rows_into(icon_store.as_ref(), &appended, cx);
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
    let sid_opt = (!search_id.trim().is_empty()).then_some(search_id);
    let query_async = query.clone();
    let (cache_key, _) = build_search_list_db_key(&query, next_page, DEFAULT_ONLINE_PER_PAGE);
    let catalog_by_id = build_apps_by_id(&app_store.read(cx).catalog.full_merged_catalog_apps);

    spawn_core_with(
        cx,
        app_store.downgrade(),
        async move {
            let l2 = read_l2_page(&core, &cache_key, &catalog_by_id).await;
            if l2.as_ref().is_some_and(|p| p.fresh_complete) {
                return (l2, None, core);
            }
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
            (l2, Some(res), core)
        },
        move |store, (l2, net_res, core), cx| {
            if !store.search.is_seq_current(seq) {
                return;
            }
            store.search.is_loading_online_more = false;
            // (页面行, has_more, has_private, 是否写回缓存)
            let page: Option<(Vec<AppSummary>, bool, bool, bool)> = match net_res {
                None => l2.map(|p| (p.rows, p.has_more, p.has_private, false)),
                Some(Ok(page_res)) => {
                    store.search.online_error = None;
                    if !page_res.sid.trim().is_empty() {
                        store.search.settle_search_id(&page_res.sid);
                        sync_icon_search_gate(store, &page_res.sid, cx);
                    }
                    apply_page_side_effects(
                        store,
                        &page_res.private_ids,
                        &page_res.confirmed_other_ids,
                        cx,
                    );
                    let has_more = page_res.rows.len() >= DEFAULT_ONLINE_PER_PAGE as usize;
                    Some((
                        page_res.rows,
                        has_more,
                        !page_res.private_ids.is_empty(),
                        !page_res.is_stale,
                    ))
                }
                Some(Err(err)) => {
                    // 错误由页面 `StatusBanner` 呈现；有过期 L2 页时先回退展示。
                    store.search.online_error = Some(classify_online_error(&err.to_string()));
                    l2.map(|p| (p.rows, p.has_more, p.has_private, false))
                }
            };
            match page {
                Some((rows, has_more, has_private, persist)) if !rows.is_empty() => {
                    let page_rows = assemble_and_hydrate(store, rows);
                    let appended =
                        append_unique_rows(&store.catalog.online_apps, &page_rows, store);
                    store.set_online_apps(appended.clone(), cx);
                    store.search.online_page = next_page;
                    store.search.online_has_more = has_more;
                    store.lazy_backfill_platforms(&appended, false, cx);
                    if persist {
                        persist_search_page_to_stores(
                            store,
                            Some(&core),
                            &query,
                            next_page,
                            DEFAULT_ONLINE_PER_PAGE,
                            &page_rows,
                            has_more,
                            has_private,
                            now_ms(),
                        );
                    } else {
                        store.search.list_cache.write(
                            &query,
                            next_page,
                            DEFAULT_ONLINE_PER_PAGE,
                            &page_rows,
                            has_more,
                            has_private,
                            now_ms(),
                            &mut store.enrich_cache,
                        );
                    }
                    queue_store_rows(store, &appended, cx);
                }
                Some(_) => store.search.online_has_more = false,
                None => {}
            }
            cx.notify();
        },
    )
    .detach();
}
