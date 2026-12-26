//! 搜索协同控制器：本地平替匹配、在线 GitHub 搜索、L1/L2 双层列表缓存水合与翻页锁。

use crate::app_runtime::{spawn_core_with, YeziGlobal};
use crate::stores::SearchPageWrite;
use crate::stores::{
    build_apps_by_id, build_search_list_db_key, classify_online_error, AppStore,
    SearchListIndexEnvelope, DEFAULT_ONLINE_PER_PAGE, SEARCH_LIST_FRESH_MS, SEARCH_LIST_TTL_MS,
};
use crate::utils::time::now_epoch_ms as now_ms;
use gpui::{App, Context, Entity, WeakEntity};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{AppSummary, HydratedRepoCard};
use yezi_core::runtime::CoreRuntime;

/// 本地结果每次展开的条数。
pub const SEARCH_LOCAL_PAGE: usize = 20;
/// 在线触底续拉冷却毫秒数。
pub const ONLINE_PULL_COOLDOWN_MS: u64 = 1000;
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

enum L2Row {
    Catalog(AppSummary),
    Cached(HydratedRepoCard),
}

/// L2 SQLite 列表索引水合结果。
struct L2Page {
    rows: Vec<L2Row>,
    has_more: bool,
    has_private: bool,
    private_ids: Vec<String>,
    complete: bool,
    cached_ms: u64,
}

impl L2Page {
    fn restore_cards(
        &mut self,
        store: &mut AppStore,
        cx: &mut Context<AppStore>,
    ) -> Vec<AppSummary> {
        store.enrich_cache.record_private_repos(&self.private_ids);
        let now = now_ms();
        let mut confirmed = Vec::new();
        let rows = self
            .rows
            .drain(..)
            .map(|row| match row {
                L2Row::Catalog(row) => row,
                L2Row::Cached(card) => {
                    let (row, other) = store.enrich_cache.restore_card(card, now);
                    if other {
                        confirmed.push(row.core.id.clone());
                    }
                    row
                }
            })
            .collect();
        store.confirm_platform_other_ids(&confirmed, cx);
        rows
    }

    /// 首页在短窗口外需要后台重验，续页在列表 TTL 内可直接追加。
    fn usable_without_fetch(&self, page: u32, now: u64) -> bool {
        let ttl = if page == 1 {
            SEARCH_LIST_FRESH_MS
        } else {
            SEARCH_LIST_TTL_MS
        };
        self.complete && now.checked_sub(self.cached_ms).is_some_and(|age| age < ttl)
    }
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
    let elapsed = now_ms().checked_sub(cached_ms)?;
    if elapsed >= SEARCH_LIST_TTL_MS {
        return None;
    }
    let missing_ids: Vec<String> = env
        .ids
        .iter()
        .filter(|id| !catalog_by_id.contains_key(&canonical_lookup_id(id)))
        .cloned()
        .collect();
    let mut fetched = HashMap::new();
    let mut private_ids = Vec::new();
    if !missing_ids.is_empty() {
        if let Ok(cards) = core.detail().get_repo_cards_batch(missing_ids).await {
            for card in cards.into_iter().flatten() {
                let key = canonical_lookup_id(&card.summary.core.id);
                if card.is_private {
                    private_ids.push(key.clone());
                }
                fetched.insert(key, card);
            }
        }
    }
    let rows: Vec<L2Row> = env
        .ids
        .iter()
        .filter_map(|id| {
            let key = canonical_lookup_id(id);
            catalog_by_id
                .get(&key)
                .cloned()
                .map(L2Row::Catalog)
                .or_else(|| fetched.remove(&key).map(L2Row::Cached))
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let complete = rows.len() == env.ids.len();
    // 旧快照可能只有整页标记。没有逐仓信息时沿用保守的退出清理范围。
    if entry.has_private && private_ids.is_empty() {
        private_ids = env.ids;
    }
    Some(L2Page {
        rows,
        has_more: env.has_more,
        has_private: entry.has_private || !private_ids.is_empty(),
        private_ids,
        cached_ms,
        complete,
    })
}

fn assemble_and_hydrate(store: &AppStore, incoming: Vec<AppSummary>) -> Vec<AppSummary> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(incoming.len());
    let now = now_ms();
    for row in incoming {
        let key = canonical_lookup_id(&row.core.id);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(store.enrich_cache.hydrate_row(row, now));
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
    let now = now_ms();
    for row in incoming {
        let key = canonical_lookup_id(&row.core.id);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(store.enrich_cache.hydrate_row(row.clone(), now));
    }
    out
}

#[derive(Clone, Copy)]
pub(super) enum PageSource<'a> {
    Disk(u64),
    Network {
        core: &'a CoreRuntime,
        stale: bool,
        auth_generation: u64,
    },
    Fallback,
}

pub(super) fn cache_online_page(
    store: &mut AppStore,
    source: PageSource<'_>,
    mut page: SearchPageWrite<'_>,
) {
    let (core, auth_generation) = match source {
        PageSource::Disk(cached_ms) => {
            page.now_ms = cached_ms;
            store.search.list_cache.index_page(&page, |_, _| {});
            return;
        }
        PageSource::Network {
            core,
            stale: false,
            auth_generation,
        } => (core, auth_generation),
        PageSource::Fallback | PageSource::Network { stale: true, .. } => return,
    };
    store
        .search
        .list_cache
        .write(&page, &mut store.enrich_cache);
    let SearchPageWrite {
        query,
        page,
        per_page,
        rows,
        has_more,
        has_private,
        ..
    } = page;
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
                Some(auth_generation),
            );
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
        store.online_search_read.cancel();
        if force_refresh {
            store.platform_filter.advance_backfill_seq();
        }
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
        let read = spawn_online_first_page(req, app_store.downgrade(), cx);
        app_store.update(cx, |store, _| store.online_search_read.replace(read));
        return;
    }

    let core = Arc::clone(&YeziGlobal::global(cx).core);
    let (cache_key, _) = build_search_list_db_key(&req.query, 1, DEFAULT_ONLINE_PER_PAGE);
    let catalog_by_id = build_apps_by_id(&app_store.read(cx).catalog.full_merged_catalog_apps);
    let read = spawn_core_with(
        cx,
        app_store.downgrade(),
        async move { read_l2_page(&core, &cache_key, &catalog_by_id).await },
        move |store, l2, cx| {
            if crate::views::ViewRoute::from_store(store) != crate::views::ViewRoute::HomeSearch
                || !store.search.is_seq_current(req.seq)
            {
                return;
            }
            if let Some(mut page) = l2 {
                let rows = page.restore_cards(store, cx);
                let fresh = page.usable_without_fetch(1, now_ms());
                let assembled = assemble_and_hydrate(store, rows);
                if !assembled.is_empty() {
                    if page.complete {
                        cache_online_page(
                            store,
                            PageSource::Disk(page.cached_ms),
                            SearchPageWrite {
                                query: &req.query,
                                page: 1,
                                per_page: DEFAULT_ONLINE_PER_PAGE,
                                rows: &assembled,
                                has_more: page.has_more,
                                has_private: page.has_private,
                                now_ms: page.cached_ms,
                            },
                        );
                    }
                    store.set_online_apps(assembled.clone(), cx);
                    store.search.online_search_performed = true;
                    store.search.online_page = 1;
                    store.search.online_has_more = page.has_more;
                    store.lazy_backfill_platforms(&assembled, false, cx);
                    if fresh {
                        store.search.is_searching_online = false;
                        cx.notify();
                        return;
                    }
                }
            }
            cx.notify();
            let read = spawn_online_first_page(req, cx.weak_entity(), cx);
            store.online_search_read.replace(read);
        },
    );
    app_store.update(cx, |store, _| store.online_search_read.replace(read));
}

/// 一次在线首屏请求的世代快照。
struct OnlineRequest {
    query: String,
    seq: u64,
    search_id: String,
    force_refresh: bool,
}

/// 本地过滤可能隐藏整页，续页依据来自服务端。
pub(super) fn show_first_online_page(
    store: &mut AppStore,
    page: yezi_core::services::OnlineSearchResult,
    cx: &mut Context<AppStore>,
) -> Vec<AppSummary> {
    store.apply_list_signals(
        &page.rows,
        &page.private_ids,
        &page.confirmed_other_ids,
        page.is_stale,
        cx,
    );
    let assembled = assemble_and_hydrate(store, page.rows);
    store.set_online_apps(assembled.clone(), cx);
    store.search.online_page = 1;
    store.search.online_has_more = page.has_more;
    assembled
}

/// 调 `search_apps_online` 拉取首屏，结果整体替换（SWR 预绘的行被重新校验结果覆盖）。
fn spawn_online_first_page(
    req: OnlineRequest,
    weak_store: WeakEntity<AppStore>,
    cx: &App,
) -> gpui::Task<()> {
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
            if crate::views::ViewRoute::from_store(store) != crate::views::ViewRoute::HomeSearch
                || !store.search.is_seq_current(req.seq)
            {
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
                    let has_private = !res.private_ids.is_empty();
                    let has_more = res.has_more;
                    let stale = res.is_stale;
                    let auth_generation = res.auth_generation;
                    let assembled = show_first_online_page(store, res, cx);
                    if !assembled.is_empty() {
                        store.lazy_backfill_platforms(&assembled, req.force_refresh, cx);
                        cache_online_page(
                            store,
                            PageSource::Network {
                                core: &core,
                                stale,
                                auth_generation,
                            },
                            SearchPageWrite {
                                query: &req.query,
                                page: 1,
                                per_page: DEFAULT_ONLINE_PER_PAGE,
                                rows: &assembled,
                                has_more,
                                has_private,
                                now_ms: now_ms(),
                            },
                        );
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
        store.search.online_more_error = None;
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
        Some((q, next_p, seq, sid))
    });
    let Some((query, next_page, seq, search_id)) = res else {
        return;
    };

    if let Some(appended) = l1_hit {
        app_store.update(cx, |s, cx| s.lazy_backfill_platforms(&appended, false, cx));
        return;
    }

    let Some(global) = YeziGlobal::try_global(cx) else {
        app_store.update(cx, |s, cx| {
            s.search.is_loading_online_more = false;
            s.search.online_more_error = Some(crate::stores::OnlineSearchErrorKind::Unavailable);
            cx.notify();
        });
        return;
    };

    let core = Arc::clone(&global.core);
    let sid_opt = (!search_id.trim().is_empty()).then_some(search_id);
    let query_async = query.clone();
    let (cache_key, _) = build_search_list_db_key(&query, next_page, DEFAULT_ONLINE_PER_PAGE);
    let catalog_by_id = build_apps_by_id(&app_store.read(cx).catalog.full_merged_catalog_apps);

    let read = spawn_core_with(
        cx,
        app_store.downgrade(),
        async move {
            let l2 = read_l2_page(&core, &cache_key, &catalog_by_id).await;
            if l2
                .as_ref()
                .is_some_and(|p| p.usable_without_fetch(next_page, now_ms()))
            {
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
            if crate::views::ViewRoute::from_store(store) != crate::views::ViewRoute::HomeSearch
                || !store.search.is_seq_current(seq)
            {
                return;
            }
            store.search.is_loading_online_more = false;
            // (页面行, has_more, has_private, 缓存来源)
            let page: Option<(Vec<AppSummary>, bool, bool, PageSource<'_>)> = match net_res {
                None => l2.map(|mut p| {
                    (
                        p.restore_cards(store, cx),
                        p.has_more,
                        p.has_private,
                        PageSource::Disk(p.cached_ms),
                    )
                }),
                Some(Ok(page_res)) => {
                    store.search.online_error = None;
                    if !page_res.sid.trim().is_empty() {
                        store.search.settle_search_id(&page_res.sid);
                        sync_icon_search_gate(store, &page_res.sid, cx);
                    }
                    store.apply_list_signals(
                        &page_res.rows,
                        &page_res.private_ids,
                        &page_res.confirmed_other_ids,
                        page_res.is_stale,
                        cx,
                    );
                    let has_more = page_res.has_more;
                    Some((
                        page_res.rows,
                        has_more,
                        !page_res.private_ids.is_empty(),
                        PageSource::Network {
                            core: &core,
                            stale: page_res.is_stale,
                            auth_generation: page_res.auth_generation,
                        },
                    ))
                }
                Some(Err(err)) => {
                    // 有缓存时页码照常前进；只有未能续页时才给出原页重试。
                    let kind = classify_online_error(&err.to_string());
                    if l2.is_some() {
                        store.search.online_error = Some(kind);
                    } else {
                        store.search.online_more_error = Some(kind);
                    }
                    l2.map(|mut p| {
                        (
                            p.restore_cards(store, cx),
                            p.has_more,
                            p.has_private,
                            PageSource::Fallback,
                        )
                    })
                }
            };
            match page {
                Some((rows, has_more, has_private, source)) if !rows.is_empty() => {
                    let page_rows = assemble_and_hydrate(store, rows);
                    let appended =
                        append_unique_rows(&store.catalog.online_apps, &page_rows, store);
                    store.set_online_apps(appended.clone(), cx);
                    store.search.online_page = next_page;
                    store.search.online_has_more = has_more;
                    store.lazy_backfill_platforms(&appended, false, cx);
                    cache_online_page(
                        store,
                        source,
                        SearchPageWrite {
                            query: &query,
                            page: next_page,
                            per_page: DEFAULT_ONLINE_PER_PAGE,
                            rows: &page_rows,
                            has_more,
                            has_private,
                            now_ms: now_ms(),
                        },
                    );
                }
                Some((_, has_more, _, _)) => {
                    if has_more {
                        store.search.online_page = next_page;
                    }
                    store.search.online_has_more = has_more;
                }
                None => {}
            }
            cx.notify();
        },
    );
    app_store.update(cx, |store, _| store.online_search_read.replace(read));
}

#[test]
fn complete_disk_page_uses_original_age_and_longer_continuation_window() {
    let mut page = L2Page {
        rows: vec![],
        has_more: false,
        has_private: false,
        private_ids: Vec::new(),
        complete: true,
        cached_ms: 5000,
    };
    let now = page.cached_ms + 20 * 60_000;
    assert!(!page.usable_without_fetch(1, now));
    assert!(page.usable_without_fetch(2, now));
    assert!(!page.usable_without_fetch(2, page.cached_ms + SEARCH_LIST_TTL_MS));
    assert!(!page.usable_without_fetch(2, page.cached_ms - 1));
    page.complete = false;
    assert!(!page.usable_without_fetch(2, now));
}
