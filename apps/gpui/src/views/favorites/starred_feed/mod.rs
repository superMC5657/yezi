//! GitHub Star 同步流（`StarredFeed`，见 ADR-0026 / ADR-0027）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{EmptyState, FilterEmptyState};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{
    is_private_starred_key, is_remote_http_url, match_platform_set_with_loading,
    select_platform_counts, AppEvent, AppStore, PlatformCounts, StarredCacheEnvelope, StarredOpts,
    StarredPageIds, StarredQueryMemory, StarredTarget, ViewType, STARRED_L2_TTL_MS,
    STARRED_OPTS_PREF_KEY, STARRED_PER_PAGE,
};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::time::now_epoch_ms;
use gpui::{
    div, prelude::FluentBuilder as _, px, App, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::IconLane;
use yezi_core::models::{AppSummary, HydratedRepoCard};

mod model;
mod view;

#[cfg(test)]
mod tests;

pub use model::*;

fn snapshot_time(cached_at: i64, now: u64) -> Option<(u64, bool)> {
    let cached_ms = u64::try_from(cached_at).ok()?.checked_mul(1000)?;
    Some((cached_ms, now.checked_sub(cached_ms)? < STARRED_L2_TTL_MS))
}

pub struct StarredFeed {
    app_store: Entity<AppStore>,
    username_input: Entity<InputState>,
    input_text: String,
    active_target: Option<StarredTarget>,
    query_key: Option<String>,
    visible: Option<std::rc::Rc<Vec<AppSummary>>>,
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

        let sub_events = cx.subscribe(&app_store, |this, _, ev: &AppEvent, cx| match ev {
            AppEvent::OAuthChanged => {
                // 同名重登也要丢弃旧会话的在途快照和分页。
                if this.query_key.as_ref().is_some_and(|key| {
                    is_private_starred_key(key)
                        || (!this.rows.is_empty()
                            && this
                                .app_store
                                .read(cx)
                                .starred_session
                                .get_query_memory(key)
                                .is_none())
                }) {
                    this.clear_active_private_view(cx);
                    return;
                }
                this.query_gen = this.query_gen.wrapping_add(1);
                this.loading = false;
                this.loading_more = false;
                cx.notify();
            }
            AppEvent::ViewNearBottom { view }
                if near_bottom_triggers_starred_paging(*view, this.active) =>
            {
                this.handle_load_more(cx);
            }
            _ => {}
        });

        let sub_store = cx.observe(&app_store, |this, _, cx| {
            this.visible = None;
            this.check_private_owner(cx);
            if this.active {
                cx.notify();
            }
        });

        let mut feed = Self {
            app_store,
            username_input,
            input_text: initial_input,
            active_target: None,
            query_key: None,
            visible: None,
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
        let raw = global.ui_pref(STARRED_OPTS_PREF_KEY);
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
        drop(global.set_ui_pref(cx, STARRED_OPTS_PREF_KEY, opts.to_json()));
    }

    fn can_read_query(key: &str, login: Option<&str>) -> bool {
        !is_private_starred_key(key)
            || login.is_some_and(|login| crate::stores::self_query_key(login) == key)
    }

    fn accepts_page(&self, gen: u64, target: &StarredTarget, cx: &App) -> bool {
        self.query_gen == gen
            && Self::can_read_query(&target.key, self.app_store.read(cx).library.active_login())
    }

    fn check_private_owner(&mut self, cx: &mut Context<Self>) {
        let login = self.app_store.read(cx).library.active_login();
        if self
            .query_key
            .as_deref()
            .is_some_and(|key| !Self::can_read_query(key, login))
        {
            self.clear_active_private_view(cx);
        }
    }

    fn clear_active_private_view(&mut self, cx: &mut Context<Self>) {
        self.query_gen = self.query_gen.wrapping_add(1);
        self.begin_icon_gate(cx);
        self.active_target = None;
        self.query_key = None;
        self.visible = None;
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
        let saved_target = {
            let store = self.app_store.read(cx);
            store
                .starred_session
                .last_query_memory()
                .map(|m| m.target.clone())
        };
        if let Some(target) = saved_target {
            if !Self::can_read_query(&target.key, self.app_store.read(cx).library.active_login()) {
                return;
            }
            let restored = self.app_store.update(cx, |s, _| {
                s.starred_session.restore_query(&target.key, now_epoch_ms())
            });
            if let Some(hit) = restored {
                self.active_target = Some(hit.memory.target.clone());
                self.query_key = Some(hit.memory.target.key.clone());
                self.pages = hit.memory.pages;
                self.has_more = hit.memory.has_more;
                self.empty_pages = hit.memory.empty_pages;
                self.page_ids = hit.memory.page_ids;
                self.visible = None;
                self.rows = hit.rows;
                return;
            }
        }
        if !has_saved_opts {
            return;
        }
        let login = self.app_store.read(cx).library.active_login();
        let Some(target) = StarredTarget::resolve(&self.input_text, login) else {
            return;
        };
        self.begin_icon_gate(cx);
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

    #[cfg(test)]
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
        self.visible = None;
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
        store.catalog.annotate_online(&self.rows)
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
            let forge = global.core.forge();
            let key = target.key.clone();
            let owner = target.owner_scope();
            drop(global.writes.enqueue(
                &global.tokio,
                Arc::clone(&global.core),
                format!("starred-cache:{key}"),
                move || forge.save_starred_feed_cache(&key, &owner, &json),
            ));
        }
    }

    fn keep_visible_stale_page(&self, force_refresh: bool, cx: &mut Context<Self>) {
        if force_refresh {
            self.backfill_platforms(&self.rows, true, cx);
        }
        cx.notify();
    }

    fn backfill_platforms(&self, rows: &[AppSummary], force_refresh: bool, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let gen = self.query_gen;
        self.app_store.update(cx, |s, cx| {
            s.lazy_backfill_platforms_then(rows, force_refresh, cx, move |_, outcome, cx| {
                if outcome.stale || outcome.patched.is_empty() {
                    return;
                }
                let _ = view.update(cx, |this, cx| {
                    if this.query_gen != gen {
                        return;
                    }
                    for row in &mut this.rows {
                        if let Some(platforms) =
                            outcome.patched.get(&canonical_lookup_id(&row.core.id))
                        {
                            row.core.platforms.clone_from(platforms);
                        }
                    }
                    this.visible = None;
                    cx.notify();
                });
            });
        });
    }

    fn queue_icons_and_backfill(
        &self,
        rows: &[AppSummary],
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        if rows.is_empty() {
            return;
        }
        self.backfill_platforms(rows, force_refresh, cx);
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
        let login = self.app_store.read(cx).library.active_login();
        let locale = Locale::current(cx);
        let Some(target) = StarredTarget::resolve(&self.input_text, login) else {
            self.error = Some(t(locale, "favorites.username_required").to_string());
            cx.notify();
            return;
        };
        self.persist_opts(&target, cx);
        self.loading_more = false;
        self.begin_icon_gate(cx);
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
                s.starred_session.restore_query(&target.key, now_epoch_ms())
            });
            if let Some(hit) = restored {
                self.active_target = Some(target.clone());
                self.query_key = Some(target.key.clone());
                self.pages = hit.memory.pages;
                self.has_more = hit.memory.has_more;
                self.empty_pages = hit.memory.empty_pages;
                self.page_ids = hit.memory.page_ids;
                self.visible = None;
                self.rows = hit.rows;
                if hit.is_fresh {
                    self.loading = false;
                    cx.notify();
                    return;
                }
            } else {
                self.active_target = Some(target.clone());
                self.query_key = Some(target.key.clone());
                self.visible = None;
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
                let forge = core.forge();
                let cache = core
                    .blocking(move || forge.get_starred_feed_cache(&cache_key))
                    .await
                    .ok()
                    .flatten();
                let entry = cache?;
                let env = StarredCacheEnvelope::parse(&entry.payload_json)?;
                let (cached_ms, is_fresh) = snapshot_time(entry.cached_at, now_epoch_ms())?;
                let all_ids: Vec<String> = env
                    .pages
                    .iter()
                    .flat_map(|p| p.ids.iter().cloned())
                    .collect();
                let expected = all_ids.len();
                let hydrated: Vec<Option<HydratedRepoCard>> = core
                    .detail()
                    .get_repo_cards_batch(all_ids)
                    .await
                    .unwrap_or_default();
                let complete = expected > 0
                    && hydrated.len() == expected
                    && hydrated.iter().all(Option::is_some);
                Some((env, hydrated, cached_ms, is_fresh && complete))
            },
            move |this, snapshot, cx| {
                if !this.accepts_page(gen, &target, cx) {
                    return;
                }
                let mut restored_any = false;
                let mut restored_fresh = false;
                if let Some((env, hydrated, cached_ms, is_fresh)) = snapshot {
                    let mut by_id = HashMap::new();
                    let mut restored_rows = Vec::new();
                    let mut confirmed_other = Vec::new();
                    let mut page_ids = Vec::new();
                    let mut empty_pages = Vec::new();
                    let max_page = env.pages.iter().map(|p| p.page).max().unwrap_or(0);
                    let now = now_epoch_ms();
                    this.app_store.update(cx, |s, _| {
                        s.starred_session.invalidate_network_sync(&target.key);
                        s.update_enrich_cache(|cache| {
                            for card in hydrated.into_iter().flatten() {
                                let (row, other) = cache.restore_card(card, now);
                                let id = canonical_lookup_id(&row.core.id);
                                if other {
                                    confirmed_other.push(id.clone());
                                }
                                by_id.insert(id, row);
                            }
                        });
                    });
                    for p in env.pages {
                        let mut p_rows = Vec::new();
                        let mut p_ids = Vec::new();
                        for id in p.ids {
                            let key = canonical_lookup_id(&id);
                            if let Some(row) = by_id.get(&key) {
                                p_ids.push(key);
                                p_rows.push(row.clone());
                            }
                        }
                        if p_rows.is_empty() {
                            empty_pages.push(p.page);
                        } else {
                            if is_fresh {
                                let p_more = l2_page_has_more(p.page, max_page, env.has_more);
                                this.app_store.update(cx, |s, _| {
                                    s.starred_session.write_page(
                                        &target.key,
                                        p.page,
                                        &p_rows,
                                        p_more,
                                        cached_ms,
                                    );
                                });
                            }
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
                        restored_fresh = is_fresh;
                        this.visible = None;
                        this.rows = restored_rows;
                        this.pages = max_page.max(1);
                        this.has_more = env.has_more;
                        this.page_ids = page_ids;
                        this.empty_pages = empty_pages;
                        this.remember_current(cx);
                        this.queue_icons_and_backfill(&this.rows.clone(), false, cx);
                    }
                }
                if sync_when_stale && !restored_fresh {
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
                (res, core.icons().lane_generation(IconLane::Starred))
            },
            move |this, (res, lane_gen), cx| {
                if !this.accepts_page(gen, &target, cx) {
                    return;
                }
                this.loading = false;
                match res {
                    Ok(page_res) => {
                        if page_res.is_stale == Some(true) && !this.rows.is_empty() {
                            this.keep_visible_stale_page(force_refresh, cx);
                            return;
                        }
                        this.pin_icon_gate(lane_gen, cx);
                        this.app_store.update(cx, |s, cx| {
                            s.record_starred_page(&target.key, 1, &page_res, now_epoch_ms(), cx);
                        });
                        let first_ids: Vec<String> = page_res
                            .rows
                            .iter()
                            .map(|r| canonical_lookup_id(&r.core.id))
                            .filter(|k| !k.is_empty())
                            .collect();
                        this.visible = None;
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
                        this.queue_icons_and_backfill(&this.rows.clone(), force_refresh, cx);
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
                if !this.accepts_page(gen, &target, cx) {
                    return;
                }
                this.loading_more = false;
                match res {
                    Ok(page_res) => {
                        this.app_store.update(cx, |s, cx| {
                            s.record_starred_page(
                                &target.key,
                                next_page,
                                &page_res,
                                now_epoch_ms(),
                                cx,
                            );
                        });
                        let new_ids: Vec<String> = page_res
                            .rows
                            .iter()
                            .map(|r| canonical_lookup_id(&r.core.id))
                            .filter(|k| !k.is_empty())
                            .collect();
                        let added = page_res.rows.clone();
                        this.visible = None;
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
                        this.queue_icons_and_backfill(&added, false, cx);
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
