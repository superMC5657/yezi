//! GitHub Star 同步流（`StarredFeed`，对标 `StarredFeed.tsx` + `useStarredFeed.ts` + ADR-0026/0027）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppCard, AppCardVariant, EmptyState, FeaturedCardGrid, FilterEmptyState, StatusBanner,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{
    annotate_online_cataloged, is_private_starred_key, is_remote_http_url,
    match_platform_set_with_loading, select_platform_counts, AppEvent, AppStore, PlatformCounts,
    StarredCacheEnvelope, StarredOpts, StarredPageIds, StarredQueryMemory, StarredTarget,
    ViewFocus, ViewType, STARRED_L2_TTL_MS, STARRED_OPTS_PREF_KEY, STARRED_PER_PAGE,
};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::IconLane;
use yezi_core::models::{AppSummary, HydratedRepoCard};

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 生成供底部提示与列表展示的已过滤 Star 数量（严格等于平台筛选后的可见卡片数）。
pub fn starred_footer_count(filtered_rows: &[AppSummary]) -> usize {
    filtered_rows.len()
}

/// 「一键收藏」候选：已收录且尚未收藏的可见行 ID（按规范键去重）。
pub fn favoritable_cataloged_ids(
    filtered_rows: &[AppSummary],
    favorite_ids: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    let mut seen = HashSet::new();
    filtered_rows
        .iter()
        .filter(|r| r.core.is_cataloged == Some(true))
        .map(|r| canonical_lookup_id(&r.core.id))
        .filter(|k| !k.is_empty() && !favorite_ids.contains(k) && seen.insert(k.clone()))
        .collect()
}

/// 滚底续拉仅在星标视图的「Star 同步」签前台时触发（收藏/关注签不发起在线分页，ADR-0019）。
pub fn near_bottom_triggers_starred_paging(view: ViewType, starred_tab_active: bool) -> bool {
    view == ViewType::Favorites && starred_tab_active
}

/// L2 快照恢复时每页的 `has_more`：非末页恒为 `true`，末页沿用信封 `has_more`。
pub fn l2_page_has_more(page: u32, max_page: u32, envelope_has_more: bool) -> bool {
    page < max_page || envelope_has_more
}

pub fn append_unique_starred_rows(
    existing: &[AppSummary],
    incoming: &[AppSummary],
) -> Vec<AppSummary> {
    let mut seen: HashSet<String> = existing
        .iter()
        .map(|r| canonical_lookup_id(&r.core.id))
        .filter(|k| !k.is_empty())
        .collect();
    let mut out = existing.to_vec();
    for row in incoming {
        let key = canonical_lookup_id(&row.core.id);
        if !key.is_empty() && seen.insert(key) {
            out.push(row.clone());
        }
    }
    out
}

pub struct StarredFeed {
    app_store: Entity<AppStore>,
    username_input: Entity<InputState>,
    input_text: String,
    active_target: Option<StarredTarget>,
    query_key: Option<String>,
    rows: Vec<AppSummary>,
    pages: u32,
    has_more: bool,
    empty_pages: Vec<u32>,
    page_ids: Vec<StarredPageIds>,
    loading: bool,
    loading_more: bool,
    error: Option<String>,
    query_gen: u64,
    auto_restored: bool,
    /// 「Star 同步」签处于前台；仅此时响应 `ViewNearBottom` 续拉（收藏/关注签不偷跑在线分页）。
    active: bool,
    _subscriptions: Vec<Subscription>,
}

impl StarredFeed {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::current(cx);
        let saved_opts = Self::load_saved_opts(cx);
        let initial_input = match &saved_opts {
            Some(StarredOpts::User { username }) => username.clone(),
            _ => String::new(),
        };
        let input_clone = initial_input.clone();
        let username_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx)
                .placeholder(t(locale, "favorites.username_placeholder"));
            if !input_clone.is_empty() {
                st.set_value(input_clone, window, cx);
            }
            st
        });

        let sub_input = cx.subscribe_in(
            &username_input,
            window,
            |this, state, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    this.input_text = state.read(cx).value().to_string();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.handle_query(cx);
                }
                _ => {}
            },
        );

        let sub_events = cx.subscribe(&app_store, |this, store, ev: &AppEvent, cx| match ev {
            AppEvent::OAuthChanged => {
                let current_login = store
                    .read(cx)
                    .library
                    .oauth_user
                    .as_ref()
                    .map(|u| u.login.to_ascii_lowercase());
                if let Some(ref qk) = this.query_key {
                    if is_private_starred_key(qk) {
                        let expected = current_login.as_deref().map(crate::stores::self_query_key);
                        if expected.as_deref() != Some(qk.as_str()) {
                            this.clear_active_private_view(cx);
                        }
                    }
                }
            }
            AppEvent::ViewNearBottom { view }
                if near_bottom_triggers_starred_paging(*view, this.active) =>
            {
                this.handle_load_more(cx);
            }
            _ => {}
        });

        let sub_store = cx.observe(&app_store, |this, store, cx| {
            let current_login = store
                .read(cx)
                .library
                .oauth_user
                .as_ref()
                .map(|u| u.login.to_ascii_lowercase());
            if let Some(ref qk) = this.query_key {
                if is_private_starred_key(qk) {
                    let expected = current_login.as_deref().map(crate::stores::self_query_key);
                    if expected.as_deref() != Some(qk.as_str()) {
                        this.clear_active_private_view(cx);
                    }
                }
            }
            cx.notify();
        });

        let mut feed = Self {
            app_store,
            username_input,
            input_text: initial_input,
            active_target: None,
            query_key: None,
            rows: Vec::new(),
            pages: 0,
            has_more: false,
            empty_pages: Vec::new(),
            page_ids: Vec::new(),
            loading: false,
            loading_more: false,
            error: None,
            query_gen: 0,
            auto_restored: false,
            active: false,
            _subscriptions: vec![sub_input, sub_events, sub_store],
        };
        feed.try_restore_initial(saved_opts.is_some(), cx);
        feed
    }

    /// 由 `FavoritesView` 同步「Star 同步」签是否处于前台。
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    fn load_saved_opts(cx: &App) -> Option<StarredOpts> {
        let global = YeziGlobal::try_global(cx)?;
        let raw = global
            .core
            .settings()
            .ui_prefs_get(STARRED_OPTS_PREF_KEY)
            .ok()
            .flatten();
        StarredOpts::parse_json(raw.as_deref())
    }

    fn persist_opts(&self, target: &StarredTarget, cx: &App) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let opts = match &target.username {
            Some(u) => StarredOpts::User {
                username: u.clone(),
            },
            None => StarredOpts::SelfAccount,
        };
        let _ = global
            .core
            .settings()
            .ui_prefs_set(STARRED_OPTS_PREF_KEY, &opts.to_json());
    }

    fn clear_active_private_view(&mut self, cx: &mut Context<Self>) {
        self.query_gen = self.query_gen.wrapping_add(1);
        self.active_target = None;
        self.query_key = None;
        self.rows.clear();
        self.pages = 0;
        self.has_more = false;
        self.empty_pages.clear();
        self.page_ids.clear();
        self.loading = false;
        self.loading_more = false;
        self.error = None;
        cx.notify();
    }

    /// 冷启动恢复：先查会话分页缓存，未命中且存有查询偏好时零网络读 SQLite L2 快照（ADR-0026 §2.5）。
    fn try_restore_initial(&mut self, has_saved_opts: bool, cx: &mut Context<Self>) {
        if self.auto_restored {
            return;
        }
        self.auto_restored = true;
        let login = self
            .app_store
            .read(cx)
            .library
            .oauth_user
            .as_ref()
            .map(|u| u.login.clone());
        let saved_target = {
            let store = self.app_store.read(cx);
            store
                .starred_session
                .last_query_memory()
                .map(|m| m.target.clone())
        };
        if let Some(target) = saved_target {
            if is_private_starred_key(&target.key)
                && login
                    .as_deref()
                    .map(crate::stores::self_query_key)
                    .as_deref()
                    != Some(target.key.as_str())
            {
                return;
            }
            let restored = self.app_store.update(cx, |s, _| {
                s.starred_session.restore_query(&target.key, now_millis())
            });
            if let Some(hit) = restored {
                self.active_target = Some(hit.memory.target.clone());
                self.query_key = Some(hit.memory.target.key.clone());
                self.pages = hit.memory.pages;
                self.has_more = hit.memory.has_more;
                self.empty_pages = hit.memory.empty_pages;
                self.page_ids = hit.memory.page_ids;
                self.rows = hit.rows;
                return;
            }
        }
        if !has_saved_opts {
            return;
        }
        let Some(target) = StarredTarget::resolve(&self.input_text, login.as_deref()) else {
            return;
        };
        self.query_gen = self.query_gen.wrapping_add(1);
        let gen = self.query_gen;
        self.active_target = Some(target.clone());
        self.query_key = Some(target.key.clone());
        self.restore_from_l2(target, gen, false, cx);
    }

    pub fn query_key(&self) -> Option<&str> {
        self.query_key.as_deref()
    }

    pub fn rows(&self) -> &[AppSummary] {
        &self.rows
    }

    pub fn set_test_rows(
        &mut self,
        query_key: impl Into<String>,
        rows: Vec<AppSummary>,
        has_more: bool,
        cx: &mut Context<Self>,
    ) {
        let key: String = query_key.into();
        self.query_key = Some(key.clone());
        self.active_target = Some(StarredTarget {
            username: (!is_private_starred_key(&key)).then(|| key.clone()),
            key,
            input: String::new(),
        });
        self.rows = rows;
        self.pages = 1;
        self.has_more = has_more;
        cx.notify();
    }

    pub fn platform_counts(&self, cx: &gpui::App) -> Option<PlatformCounts> {
        if self.query_key.is_none() || self.rows.is_empty() {
            return None;
        }
        let store = self.app_store.read(cx);
        let annotated = self.annotated_rows(store);
        Some(select_platform_counts(
            &annotated,
            &store.platform_filter.resolved_other_ids,
        ))
    }

    fn annotated_rows(&self, store: &AppStore) -> Vec<AppSummary> {
        annotate_online_cataloged(
            &self.rows,
            &store.catalog.full_merged_catalog_apps,
            &store.catalog.local_library_summaries,
        )
    }

    pub fn filtered_rows(&self, cx: &gpui::App) -> Vec<AppSummary> {
        let store = self.app_store.read(cx);
        let annotated = self.annotated_rows(store);
        annotated
            .into_iter()
            .filter(|app| {
                match_platform_set_with_loading(
                    Some(app.core.id.as_str()),
                    &app.core.platforms,
                    &store.platform_filter.selected_platforms,
                    &store.platform_filter.resolved_other_ids,
                )
            })
            .collect()
    }

    fn remember_current(&self, cx: &mut Context<Self>) {
        let Some(ref target) = self.active_target else {
            return;
        };
        let mem = StarredQueryMemory {
            target: target.clone(),
            pages: self.pages,
            has_more: self.has_more,
            empty_pages: self.empty_pages.clone(),
            page_ids: self.page_ids.clone(),
        };
        self.app_store.update(cx, |s, _| {
            s.starred_session.remember_query(mem);
        });
    }

    fn persist_l2_snapshot(&self, target: &StarredTarget, cx: &App) {
        let is_synced = self
            .app_store
            .read(cx)
            .starred_session
            .is_network_synced(&target.key);
        if !is_synced {
            return;
        }
        let Some(envelope) = StarredCacheEnvelope::from_pages(&self.page_ids, self.has_more) else {
            return;
        };
        let Some(json) = envelope.to_json() else {
            return;
        };
        if let Some(global) = YeziGlobal::try_global(cx) {
            let _ = global.core.forge().save_starred_feed_cache(
                &target.key,
                &target.owner_scope(),
                &json,
            );
        }
    }

    fn queue_icons_and_backfill(&self, rows: &[AppSummary], cx: &mut Context<Self>) {
        if rows.is_empty() {
            return;
        }
        self.app_store.update(cx, |s, cx| {
            s.lazy_backfill_platforms(rows, false, cx);
        });
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            let pairs: Vec<(String, String)> = rows
                .iter()
                .filter(|r| is_remote_http_url(&r.core.icon))
                .map(|r| (r.core.id.clone(), r.core.icon.clone()))
                .collect();
            if !pairs.is_empty() {
                icon_store.update(cx, |store, cx| {
                    let refs: Vec<(&str, &str)> = pairs
                        .iter()
                        .map(|(id, url)| (id.as_str(), url.as_str()))
                        .collect();
                    store.queue_assembled_row_icons(&refs, cx);
                });
            }
        }
    }

    pub fn handle_query(&mut self, cx: &mut Context<Self>) {
        let login = self
            .app_store
            .read(cx)
            .library
            .oauth_user
            .as_ref()
            .map(|u| u.login.clone());
        let locale = Locale::current(cx);
        let Some(target) = StarredTarget::resolve(&self.input_text, login.as_deref()) else {
            self.error = Some(t(locale, "favorites.username_required").to_string());
            cx.notify();
            return;
        };
        self.persist_opts(&target, cx);
        self.query_gen = self.query_gen.wrapping_add(1);
        let gen = self.query_gen;
        self.error = None;

        let resync = self.query_key.as_deref() == Some(target.key.as_str())
            && self
                .active_target
                .as_ref()
                .is_some_and(|t| t.key == target.key);

        if !resync {
            let restored = self.app_store.update(cx, |s, _| {
                s.starred_session.restore_query(&target.key, now_millis())
            });
            if let Some(hit) = restored {
                self.active_target = Some(target.clone());
                self.query_key = Some(target.key.clone());
                self.pages = hit.memory.pages;
                self.has_more = hit.memory.has_more;
                self.empty_pages = hit.memory.empty_pages;
                self.page_ids = hit.memory.page_ids;
                self.rows = hit.rows;
                if hit.is_fresh {
                    self.loading = false;
                    cx.notify();
                    return;
                }
            } else {
                self.active_target = Some(target.clone());
                self.query_key = Some(target.key.clone());
                self.rows.clear();
                self.pages = 0;
                self.has_more = false;
                self.empty_pages.clear();
                self.page_ids.clear();
                self.loading = true;
                cx.notify();

                self.restore_from_l2(target, gen, true, cx);
                return;
            }
        }

        self.fetch_first_page_from_network(target, gen, resync, cx);
    }

    /// 零网络读 SQLite L2 快照并水合卡片；`sync_when_stale` 为真时快照缺失或过期再同步第 1 页。
    fn restore_from_l2(
        &mut self,
        target: StarredTarget,
        gen: u64,
        sync_when_stale: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            self.loading = false;
            return;
        };
        self.loading = true;
        cx.notify();
        let cache_key = target.key.clone();
        spawn_core(
            cx,
            async move {
                let cache = core
                    .forge()
                    .get_starred_feed_cache(&cache_key)
                    .ok()
                    .flatten();
                let Some(entry) = cache else {
                    return (None, Vec::new(), false);
                };
                let Some(env) = StarredCacheEnvelope::parse(&entry.payload_json) else {
                    return (None, Vec::new(), false);
                };
                let elapsed_ms =
                    now_millis().saturating_sub((entry.cached_at.max(0) as u64) * 1000);
                let is_fresh = elapsed_ms < STARRED_L2_TTL_MS;
                let all_ids: Vec<String> = env
                    .pages
                    .iter()
                    .flat_map(|p| p.ids.iter().cloned())
                    .collect();
                let hydrated: Vec<Option<HydratedRepoCard>> = core
                    .detail()
                    .get_repo_cards_batch(all_ids)
                    .await
                    .unwrap_or_default();
                (Some(env), hydrated, is_fresh)
            },
            move |this, (env_opt, hydrated, is_fresh), cx| {
                if this.query_gen != gen {
                    return;
                }
                let mut restored_any = false;
                if let Some(env) = env_opt {
                    let by_id: HashMap<String, HydratedRepoCard> = hydrated
                        .into_iter()
                        .flatten()
                        .map(|c| (canonical_lookup_id(&c.summary.core.id), c))
                        .collect();
                    let mut restored_rows = Vec::new();
                    let mut confirmed_other = Vec::new();
                    let mut page_ids = Vec::new();
                    let mut empty_pages = Vec::new();
                    let max_page = env.pages.iter().map(|p| p.page).max().unwrap_or(0);
                    let now = now_millis();
                    for p in env.pages {
                        let mut p_rows = Vec::new();
                        let mut p_ids = Vec::new();
                        for id in p.ids {
                            if let Some(card) = by_id.get(&canonical_lookup_id(&id)) {
                                if card.confirmed_other {
                                    confirmed_other.push(card.summary.core.id.clone());
                                }
                                p_ids.push(canonical_lookup_id(&card.summary.core.id));
                                p_rows.push(card.summary.clone());
                            }
                        }
                        if p_rows.is_empty() {
                            empty_pages.push(p.page);
                        } else {
                            let p_more = l2_page_has_more(p.page, max_page, env.has_more);
                            this.app_store.update(cx, |s, _| {
                                s.starred_session.write_page(
                                    &target.key,
                                    p.page,
                                    &p_rows,
                                    p_more,
                                    now,
                                );
                            });
                            restored_rows = append_unique_starred_rows(&restored_rows, &p_rows);
                            page_ids.push(StarredPageIds {
                                page: p.page,
                                ids: p_ids,
                            });
                        }
                    }
                    if !confirmed_other.is_empty() {
                        this.app_store.update(cx, |s, cx| {
                            s.confirm_platform_other_ids(&confirmed_other, cx);
                        });
                    }
                    if !restored_rows.is_empty() {
                        restored_any = true;
                        this.rows = restored_rows;
                        this.pages = max_page.max(1);
                        this.has_more = env.has_more;
                        this.page_ids = page_ids;
                        this.empty_pages = empty_pages;
                        this.remember_current(cx);
                        this.queue_icons_and_backfill(&this.rows.clone(), cx);
                    }
                }
                if sync_when_stale && !(restored_any && is_fresh) {
                    this.fetch_first_page_from_network(target, gen, false, cx);
                    return;
                }
                this.loading = false;
                if !restored_any && !sync_when_stale {
                    this.active_target = None;
                    this.query_key = None;
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 新查询：推进 Starred 图标通道水位丢弃上一查询的在途补图，待 core 分配世代后再钉住。
    fn begin_icon_gate(&self, cx: &mut Context<Self>) {
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            icon_store.update(cx, |s, _| {
                s.advance_starred_gate();
                s.set_starred_gate(None);
            });
        }
    }

    fn pin_icon_gate(&self, lane_gen: u64, cx: &mut Context<Self>) {
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            icon_store.update(cx, |s, _| {
                s.set_starred_gate(Some(lane_gen));
            });
        }
    }

    /// 将可见的已收录且未收藏的 Star 行批量加入收藏。
    fn favorite_loaded_cataloged(&mut self, cx: &mut Context<Self>) {
        let filtered = self.filtered_rows(cx);
        let ids = {
            let store = self.app_store.read(cx);
            favoritable_cataloged_ids(&filtered, &store.library.favorite_ids)
        };
        if ids.is_empty() {
            return;
        }
        self.app_store.update(cx, |s, cx| {
            for id in &ids {
                s.toggle_favorite(id, false, cx);
            }
        });
    }

    fn fetch_first_page_from_network(
        &mut self,
        target: StarredTarget,
        gen: u64,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            self.loading = false;
            return;
        };
        self.loading = true;
        self.begin_icon_gate(cx);
        cx.notify();

        let username = target.username.clone();
        spawn_core(
            cx,
            async move {
                let res = core
                    .forge()
                    .list_github_starred(
                        username.as_deref(),
                        Some(1),
                        Some(STARRED_PER_PAGE),
                        force_refresh,
                    )
                    .await;
                (res, IconLane::Starred.current())
            },
            move |this, (res, lane_gen), cx| {
                if this.query_gen != gen {
                    return;
                }
                this.loading = false;
                match res {
                    Ok(page_res) => {
                        this.pin_icon_gate(lane_gen, cx);
                        this.app_store.update(cx, |s, cx| {
                            s.starred_session.mark_network_synced(&target.key);
                            if !page_res.confirmed_other_ids.is_empty() {
                                s.confirm_platform_other_ids(&page_res.confirmed_other_ids, cx);
                            }
                            if !page_res.rows.is_empty() {
                                s.starred_session.write_page(
                                    &target.key,
                                    1,
                                    &page_res.rows,
                                    page_res.has_more,
                                    now_millis(),
                                );
                            }
                        });
                        let first_ids: Vec<String> = page_res
                            .rows
                            .iter()
                            .map(|r| canonical_lookup_id(&r.core.id))
                            .filter(|k| !k.is_empty())
                            .collect();
                        this.rows = page_res.rows;
                        this.pages = 1;
                        this.has_more = page_res.has_more;
                        this.empty_pages = if this.rows.is_empty() {
                            vec![1]
                        } else {
                            Vec::new()
                        };
                        this.page_ids = vec![StarredPageIds {
                            page: 1,
                            ids: first_ids,
                        }];
                        this.remember_current(cx);
                        if page_res.is_stale != Some(true) {
                            this.persist_l2_snapshot(&target, cx);
                        }
                        this.queue_icons_and_backfill(&this.rows.clone(), cx);
                    }
                    Err(err) => {
                        this.error = Some(err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn handle_load_more(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.active_target.clone() else {
            return;
        };
        if self.loading || self.loading_more || !self.has_more {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let gen = self.query_gen;
        let next_page = self.pages + 1;
        self.loading_more = true;
        self.error = None;
        cx.notify();

        let username = target.username.clone();
        spawn_core(
            cx,
            async move {
                core.forge()
                    .list_github_starred(
                        username.as_deref(),
                        Some(next_page),
                        Some(STARRED_PER_PAGE),
                        false,
                    )
                    .await
            },
            move |this, res, cx| {
                if this.query_gen != gen {
                    return;
                }
                this.loading_more = false;
                match res {
                    Ok(page_res) => {
                        this.app_store.update(cx, |s, cx| {
                            if !page_res.confirmed_other_ids.is_empty() {
                                s.confirm_platform_other_ids(&page_res.confirmed_other_ids, cx);
                            }
                            if !page_res.rows.is_empty() {
                                s.starred_session.write_page(
                                    &target.key,
                                    next_page,
                                    &page_res.rows,
                                    page_res.has_more,
                                    now_millis(),
                                );
                            }
                        });
                        let new_ids: Vec<String> = page_res
                            .rows
                            .iter()
                            .map(|r| canonical_lookup_id(&r.core.id))
                            .filter(|k| !k.is_empty())
                            .collect();
                        let added = page_res.rows.clone();
                        this.rows = append_unique_starred_rows(&this.rows, &page_res.rows);
                        this.pages = next_page;
                        this.has_more = page_res.has_more;
                        this.page_ids.retain(|p| p.page != next_page);
                        this.page_ids.push(StarredPageIds {
                            page: next_page,
                            ids: new_ids,
                        });
                        this.remember_current(cx);
                        if page_res.is_stale != Some(true) {
                            this.persist_l2_snapshot(&target, cx);
                        }
                        this.queue_icons_and_backfill(&added, cx);
                    }
                    Err(err) => {
                        this.error = Some(err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }
}

impl Render for StarredFeed {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let oauth_login = self
            .app_store
            .read(cx)
            .library
            .oauth_user
            .as_ref()
            .map(|u| u.login.clone());
        let filtered_rows = self.filtered_rows(cx);
        let total_loaded = self.rows.len();
        let filtered_count = starred_footer_count(&filtered_rows);

        let favoritable_count = {
            let store = self.app_store.read(cx);
            favoritable_cataloged_ids(&filtered_rows, &store.library.favorite_ids).len()
        };
        let cards: Vec<AnyElement> = filtered_rows
            .iter()
            .enumerate()
            .map(|(ix, app)| {
                let store_move = self.app_store.clone();
                AppCard::new(
                    SharedString::from(format!("starred-card-{ix}-{}", app.core.id)),
                    app.clone(),
                )
                .variant(AppCardVariant::FeaturedCard)
                .bind_app_store(self.app_store.clone(), cx)
                .on_move_in(move |summary, _, cx| {
                    store_move.update(cx, |s, cx| s.move_in_to_draft(summary.clone(), cx));
                })
                .into_any_element()
            })
            .collect();

        let store_login_nav = self.app_store.clone();
        let store_reset_plat = self.app_store.clone();

        v_flex()
            .id("starred-feed-root")
            .w_full()
            .gap(px(14.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .p(px(14.0))
                    .rounded(theme.radii.lg)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_card)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(220.0))
                            .gap(px(4.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Icon::new(YeziIcon::Star)
                                            .size(px(15.0))
                                            .text_color(palette.text_primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme.typography.base)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .child(
                                                t(locale, "favorites.sync_starred_title")
                                                    .to_string(),
                                            ),
                                    )
                                    .when_some(oauth_login.clone(), |this, user| {
                                        this.child(
                                            div()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(t_args(
                                                    locale,
                                                    "favorites.logged_in_as",
                                                    &[("user", user.as_str())],
                                                )),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "favorites.sync_starred_desc").to_string()),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(px(200.0))
                                    .child(Input::new(&self.username_input).xsmall()),
                            )
                            .child(
                                Button::new("starred-sync-btn")
                                    .primary()
                                    .xsmall()
                                    .compact()
                                    .disabled(self.loading)
                                    .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.0)))
                                    .label(if self.loading {
                                        t(locale, "favorites.syncing")
                                    } else {
                                        t(locale, "favorites.sync_now")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_query(cx);
                                    })),
                            ),
                    ),
            )
            .when_some(self.error.clone(), |this, err| {
                this.child(StatusBanner::new(
                    NoticeTone::Error,
                    t_args(locale, "favorites.sync_error", &[("error", err.as_str())]),
                ))
            })
            .child(if self.query_key.is_none() {
                let mut empty = EmptyState::new()
                    .title(t(locale, "favorites.not_synced_title"))
                    .icon(YeziIcon::Star)
                    .description(t(locale, "favorites.not_synced_desc"));
                if oauth_login.is_none() {
                    empty = empty.action(
                        Button::new("starred-go-login")
                            .secondary()
                            .small()
                            .icon(Icon::new(YeziIcon::LogIn).size(px(13.0)))
                            .label(t(locale, "launchpad.go_login"))
                            .on_click(move |_, _, cx| {
                                store_login_nav.update(cx, |s, cx| {
                                    s.navigate_with_focus(
                                        ViewType::Settings,
                                        Some(ViewFocus::SettingsAccount),
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                empty.into_any_element()
            } else if total_loaded == 0 && !self.loading {
                EmptyState::new()
                    .title(t(locale, "favorites.sync_starred_title"))
                    .icon(YeziIcon::Star)
                    .description(t(locale, "favorites.starred_zero_desc"))
                    .into_any_element()
            } else if filtered_count == 0 && total_loaded > 0 {
                FilterEmptyState::new(
                    "starred-filter-empty-reset",
                    t(locale, "favorites.starred_filter_empty_title").to_string(),
                    t(locale, "favorites.reset_device_filter").to_string(),
                    move |_, _, cx| {
                        store_reset_plat.update(cx, |s, cx| s.reset_platform_filter(cx));
                    },
                )
                .icon(YeziIcon::Star)
                .description(t(locale, "favorites.starred_filter_empty_desc").to_string())
                .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .gap(px(14.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .child(t(locale, "favorites.starred_order_hint").to_string()),
                            )
                            .child(
                                Button::new("starred-favorite-cataloged")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .disabled(favoritable_count == 0)
                                    .icon(Icon::new(YeziIcon::Star).size(px(13.0)))
                                    .label(t(locale, "favorites.favorite_loaded_cataloged"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.favorite_loaded_cataloged(cx);
                                    })),
                            ),
                    )
                    .child(FeaturedCardGrid::new("starred-feed-grid", cards))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_center()
                            .py(px(8.0))
                            .child(if self.has_more {
                                Button::new("starred-load-more")
                                    .secondary()
                                    .small()
                                    .disabled(self.loading_more)
                                    .icon(Icon::new(YeziIcon::ChevronsDown).size(px(13.0)))
                                    .label(if self.loading_more {
                                        t(locale, "favorites.syncing")
                                    } else {
                                        t(locale, "favorites.starred_load_more")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_load_more(cx);
                                    }))
                                    .into_any_element()
                            } else {
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_tertiary)
                                    .child(t_args(
                                        locale,
                                        "favorites.starred_end",
                                        &[("count", &filtered_count.to_string())],
                                    ))
                                    .into_any_element()
                            }),
                    )
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use yezi_core::events::CoreEvent;
    use yezi_core::models::AppCore;
    use yezi_core::oauth::OAuthUser;

    fn star_app(id: &str, platforms: Vec<&str>) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: id.to_string(),
                description_en: None,
                owner: "acme".to_string(),
                repo: id.to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "desc".to_string(),
                stars: 100,
                forks: 5,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "dev".to_string(),
                is_verified: true,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: platforms.into_iter().map(str::to_string).collect(),
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[gpui::test]
    fn private_me_starred_cache_clears_immediately_on_logout_and_oauth_expired(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, _| {
                s.library.oauth_user = Some(OAuthUser {
                    login: "Alice".to_string(),
                    avatar_url: String::new(),
                    has_list_scope: true,
                    has_org_scope: true,
                    is_expired: false,
                });
                let key = crate::stores::self_query_key("Alice");
                s.starred_session.note_login(Some("Alice"));
                s.starred_session.remember_query(StarredQueryMemory {
                    target: StarredTarget {
                        username: None,
                        key: key.clone(),
                        input: String::new(),
                    },
                    pages: 1,
                    has_more: false,
                    empty_pages: Vec::new(),
                    page_ids: Vec::new(),
                });
                s.starred_session.write_page(
                    &key,
                    1,
                    &[star_app("acme/private-repo", vec!["windows"])],
                    false,
                    1_000,
                );
                // Also store a public query to ensure it stays intact when private clears.
                s.starred_session.remember_query(StarredQueryMemory {
                    target: StarredTarget {
                        username: Some("torvalds".to_string()),
                        key: "user:torvalds".to_string(),
                        input: "torvalds".to_string(),
                    },
                    pages: 1,
                    has_more: false,
                    empty_pages: Vec::new(),
                    page_ids: Vec::new(),
                });
            });
            store
        });

        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.starred_session.private_memory_count(), 1);
            assert_eq!(s.starred_session.private_page_count(), 1);
            assert_eq!(s.starred_session.memory_count(), 2);
        });

        // 1. CoreEvent::OAuthExpired immediately clears `@me:` private Star cache
        store.update(cx, |s, cx| {
            s.handle_core_event(&CoreEvent::OAuthExpired, cx);
        });
        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.starred_session.private_memory_count(), 0);
            assert_eq!(s.starred_session.private_page_count(), 0);
            assert!(s
                .starred_session
                .get_query_memory("user:torvalds")
                .is_some());
        });

        // 2. Switching account also clears old `@me:` private cache
        store.update(cx, |s, _| {
            let key_bob = crate::stores::self_query_key("Bob");
            s.starred_session.note_login(Some("Bob"));
            s.starred_session.write_page(
                &key_bob,
                1,
                &[star_app("bob/secret", vec!["linux"])],
                false,
                2_000,
            );
            assert_eq!(s.starred_session.private_page_count(), 1);

            s.starred_session.note_login(Some("Carol"));
            assert_eq!(s.starred_session.private_page_count(), 0);
        });
    }

    #[test]
    fn l2_restore_marks_every_non_last_page_as_having_more() {
        assert!(l2_page_has_more(1, 3, false));
        assert!(l2_page_has_more(2, 3, false));
        assert!(!l2_page_has_more(3, 3, false));
        assert!(l2_page_has_more(3, 3, true));
    }

    #[test]
    fn favoritable_ids_only_include_unfavorited_cataloged_rows() {
        let mut uncataloged = star_app("acme/raw", vec!["windows"]);
        uncataloged.core.is_cataloged = Some(false);
        let rows = vec![
            star_app("acme/a", vec!["windows"]),
            star_app("Acme/A", vec!["windows"]),
            star_app("acme/b", vec!["linux"]),
            uncataloged,
        ];
        let favs: std::collections::BTreeSet<String> =
            [canonical_lookup_id("acme/b")].into_iter().collect();
        assert_eq!(
            favoritable_cataloged_ids(&rows, &favs),
            vec![canonical_lookup_id("acme/a")]
        );
    }

    #[test]
    fn near_bottom_only_paginates_online_on_active_starred_tab() {
        assert!(near_bottom_triggers_starred_paging(
            ViewType::Favorites,
            true
        ));
        assert!(!near_bottom_triggers_starred_paging(
            ViewType::Favorites,
            false
        ));
        assert!(!near_bottom_triggers_starred_paging(ViewType::Home, true));
    }

    #[test]
    fn starred_feed_footer_count_uses_filtered_rows_length() {
        let rows = vec![
            star_app("acme/a", vec!["windows"]),
            star_app("acme/b", vec!["windows"]),
        ];
        assert_eq!(starred_footer_count(&rows), 2);
        assert_eq!(starred_footer_count(&[]), 0);
    }
}
