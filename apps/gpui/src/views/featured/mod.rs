//! 精选页（`FeaturedView`）：基于本地亲和度画像的 `HeroBanner`、冷启动 `InterestPicker`、
//! 可解释推荐货架、`FeedbackMenu` 负反馈与 `RecentStrip` 最近浏览条。

pub mod feedback_menu;
pub mod hero_banner;
pub mod interest_picker;
pub mod reasons;
pub mod recent_strip;
pub mod shelf_card;

pub use feedback_menu::FeedbackMenu;
pub use hero_banner::{HeroBanner, HERO_VISUAL_MIN_WIDTH};
pub use interest_picker::InterestPicker;
pub use reasons::{category_name, format_reason, format_reasons, seed_display_name, seed_phrase};
pub use recent_strip::{RecentStrip, RECENT_SECTION_MAX};
pub use shelf_card::{ShelfCard, SHELF_CARD_MAX};

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, EmptyState, FeaturedCardGrid, FeaturedGridVariant, FilterEmptyState, StatusBanner,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::selectors::annotate_is_cataloged;
use crate::stores::{
    build_apps_by_id, build_catalog_id_set, AppEvent, AppStore, OpenModal, ViewFocus, ViewType,
};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AsyncApp, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Task, WeakEntity, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use yezi_core::db::FeedbackScope;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;
use yezi_core::recommend::{
    FeaturedPage, FeaturedPick, FeaturedShelf, ProfileState, SeedRelation, ShelfKind,
};

mod model;
mod view;

#[cfg(test)]
mod tests;

pub use model::*;

/// 精选页视图实体。
pub struct FeaturedView {
    app_store: Entity<AppStore>,
    visit_seed: u32,
    page: Option<FeaturedPage>,
    loading: bool,
    failed: bool,
    issued_seq: u64,
    applied_seq: u64,
    last_allowed_sig: String,
    was_route_active: bool,
    dismissed_app_ids: HashSet<String>,
    dismissed_categories: HashSet<String>,
    picker_skipped: bool,
    off_hint_closed: bool,
    selected_interests: BTreeSet<String>,
    interest_empty_error: bool,
    interest_saving: bool,
    debounce_task: Option<Task<()>>,
    fetch_count_for_test: usize,
    /// 最近浏览列表签名（`app_id@viewed_at`），变化时重绘 `RecentStrip`。
    recent_sig: String,
    /// 详情弹层栈签名，变化（打开/切换/关闭详情）时拉取最新浏览记录。
    detail_sig: String,
    _subscriptions: Vec<Subscription>,
}

impl FeaturedView {
    pub fn new(app_store: Entity<AppStore>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub_store = cx.observe(&app_store, |this, store, cx| {
            this.on_store_changed(store, cx);
        });
        let sub_events = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| {
            this.on_app_event(event, cx);
        });

        let (is_active, allowed_ids, sig) = Self::read_route_and_allowed(app_store.read(cx));
        let (recent_sig, detail_sig) = Self::read_recent_signatures(app_store.read(cx));
        let mut view = Self {
            app_store,
            visit_seed: next_visit_seed(),
            page: None,
            loading: is_active && !allowed_ids.is_empty(),
            failed: false,
            issued_seq: 0,
            applied_seq: 0,
            last_allowed_sig: sig,
            was_route_active: is_active,
            dismissed_app_ids: HashSet::new(),
            dismissed_categories: HashSet::new(),
            picker_skipped: false,
            off_hint_closed: false,
            selected_interests: BTreeSet::new(),
            interest_empty_error: false,
            interest_saving: false,
            debounce_task: None,
            fetch_count_for_test: 0,
            recent_sig,
            detail_sig,
            _subscriptions: vec![sub_store, sub_events],
        };

        if is_active && !allowed_ids.is_empty() {
            view.trigger_fetch(allowed_ids, cx);
        }
        view
    }

    fn is_featured_route(store: &AppStore) -> bool {
        store.current_view() == ViewType::Home && store.catalog.search_query.trim().is_empty()
    }

    fn read_route_and_allowed(store: &AppStore) -> (bool, Vec<String>, String) {
        crate::frame_trace::count("filter.featured");
        let active = Self::is_featured_route(store);
        let mut ids: Vec<String> = store
            .catalog_platform_filtered_apps()
            .into_iter()
            .map(|a| a.core.id.to_lowercase())
            .collect();
        ids.sort();
        ids.dedup();
        let sig = ids.join("\n");
        (active, ids, sig)
    }

    fn read_recent_signatures(store: &AppStore) -> (String, String) {
        let recent = store
            .catalog
            .recently_viewed
            .iter()
            .map(|r| format!("{}@{}", r.summary.core.id, r.viewed_at))
            .collect::<Vec<_>>()
            .join(
                "
",
            );
        let detail = store
            .navigation
            .modal_stack
            .iter()
            .filter_map(|m| match m {
                OpenModal::AppDetail { app_id, .. } => Some(app_id.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(
                "
",
            );
        (recent, detail)
    }

    /// 详情打开/关闭后重新拉取浏览记录，浏览记录变化后重绘 `RecentStrip`。
    fn sync_recent_strip(&mut self, store: &Entity<AppStore>, cx: &mut Context<Self>) {
        let (recent_sig, detail_sig) = Self::read_recent_signatures(store.read(cx));
        if detail_sig != self.detail_sig {
            self.detail_sig = detail_sig;
            let store = store.clone();
            cx.defer(move |cx| store.update(cx, |s, cx| s.reload_recent_views(cx)));
        }
        if recent_sig != self.recent_sig {
            self.recent_sig = recent_sig;
            cx.notify();
        }
    }

    pub fn visit_seed(&self) -> u32 {
        self.visit_seed
    }

    pub fn page(&self) -> Option<&FeaturedPage> {
        self.page.as_ref()
    }

    pub fn fetch_count(&self) -> usize {
        self.fetch_count_for_test
    }

    /// 供单测注入预组装精选页（模拟冷启动 / 离屏回放）。
    #[cfg(test)]
    pub fn set_page_for_test(&mut self, page: FeaturedPage, cx: &mut Context<Self>) {
        self.page = Some(page);
        self.loading = false;
        self.failed = false;
        cx.notify();
    }

    /// 点击「换一批」：生成新 32 位 `visit_seed` 并立即重新拉取整页货架。
    pub fn rotate_batch(&mut self, cx: &mut Context<Self>) {
        self.visit_seed = rotate_visit_seed(self.visit_seed);
        self.dismissed_app_ids.clear();
        self.dismissed_categories.clear();
        let (_, allowed_ids, sig) = Self::read_route_and_allowed(self.app_store.read(cx));
        self.last_allowed_sig = sig;
        if !allowed_ids.is_empty() {
            self.trigger_fetch(allowed_ids, cx);
        } else {
            cx.notify();
        }
    }

    /// 本地立即剔除负反馈应用或整类货架，同时异步写入后端；失败时回滚并提示。
    pub fn dismiss_pick(&mut self, app: &AppSummary, scope: FeedbackScope, cx: &mut Context<Self>) {
        let app_key = canonical_lookup_id(&app.core.id);
        let cat_key = app.core.category.trim().to_ascii_lowercase();
        let prev_app_inserted = if !app_key.is_empty() {
            self.dismissed_app_ids.insert(app_key.clone())
        } else {
            false
        };
        let prev_cat_inserted = if scope == FeedbackScope::Category && !cat_key.is_empty() {
            self.dismissed_categories.insert(cat_key.clone())
        } else {
            false
        };
        cx.notify();

        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let target = if scope == FeedbackScope::App {
            app.core.id.clone()
        } else {
            cat_key.clone()
        };
        let app_id_opt = (scope == FeedbackScope::Category).then(|| app.core.id.clone());

        spawn_core(
            cx,
            async move {
                core.social()
                    .dismiss_featured(&target, scope, app_id_opt.as_deref())
            },
            move |this, res, cx| {
                if res.is_err() {
                    if prev_app_inserted {
                        this.dismissed_app_ids.remove(&app_key);
                    }
                    if prev_cat_inserted {
                        this.dismissed_categories.remove(&cat_key);
                    }
                    let msg = t(Locale::current(cx), "featured.feedback.failed").to_string();
                    this.app_store.update(cx, |s, cx| {
                        s.emit_toast(msg, NoticeTone::Error, cx);
                    });
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn on_app_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        match event {
            AppEvent::AffinityUpdated | AppEvent::CatalogSynced => {
                let (active, allowed_ids, sig) =
                    Self::read_route_and_allowed(self.app_store.read(cx));
                self.last_allowed_sig = sig;
                if active && !allowed_ids.is_empty() {
                    self.trigger_fetch(allowed_ids, cx);
                }
            }
            _ => {}
        }
    }

    fn on_store_changed(&mut self, store: Entity<AppStore>, cx: &mut Context<Self>) {
        crate::frame_trace::count("observe.featured");
        let (active, allowed_ids, sig) = Self::read_route_and_allowed(store.read(cx));
        let became_active = !self.was_route_active && active;
        self.was_route_active = active;
        self.sync_recent_strip(&store, cx);

        if !active {
            self.debounce_task = None;
            return;
        }

        if became_active {
            self.visit_seed = rotate_visit_seed(self.visit_seed);
            self.dismissed_app_ids.clear();
            self.dismissed_categories.clear();
            self.last_allowed_sig = sig;
            if !allowed_ids.is_empty() {
                self.trigger_fetch(allowed_ids, cx);
            } else {
                self.loading = false;
                cx.notify();
            }
            return;
        }

        if sig != self.last_allowed_sig {
            self.last_allowed_sig = sig;
            self.debounce_task = None;
            if allowed_ids.is_empty() {
                self.loading = false;
                cx.notify();
                return;
            }
            if self.page.is_none() {
                self.trigger_fetch(allowed_ids, cx);
            } else {
                let ids_debounced = allowed_ids;
                self.debounce_task = Some(cx.spawn(
                    async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                        cx.background_executor()
                            .timer(Duration::from_millis(ALLOWED_IDS_DEBOUNCE_MS))
                            .await;
                        let _ = this.update(cx, |view, cx| {
                            view.trigger_fetch(ids_debounced, cx);
                        });
                    },
                ));
            }
        }
    }

    fn trigger_fetch(&mut self, allowed_ids: Vec<String>, cx: &mut Context<Self>) {
        crate::frame_trace::count("request.featured");
        if allowed_ids.is_empty() {
            self.loading = false;
            cx.notify();
            return;
        }
        self.issued_seq = self.issued_seq.wrapping_add(1);
        let seq = self.issued_seq;
        self.fetch_count_for_test += 1;
        self.loading = true;
        self.failed = false;
        cx.notify();

        let Some(global) = YeziGlobal::try_global(cx) else {
            self.loading = false;
            cx.notify();
            return;
        };

        let seed = self.visit_seed as u64;
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { core.catalog().get_featured_page(seed, Some(allowed_ids)) },
            move |this, res, cx| {
                if seq <= this.applied_seq {
                    return;
                }
                match res {
                    Ok(page) => {
                        this.applied_seq = seq;
                        this.page = Some(page);
                        this.failed = false;
                        if seq == this.issued_seq {
                            this.loading = false;
                        }
                        this.queue_visible_icons(cx);
                    }
                    Err(_) => {
                        if seq == this.issued_seq {
                            this.failed = true;
                            this.loading = false;
                        }
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn queue_visible_icons(&self, cx: &mut App) {
        crate::frame_trace::count("preheat.featured");
        let Some(page) = &self.page else {
            return;
        };
        let store = self.app_store.read(cx);
        let Some(icon_store) = store.icon_store() else {
            return;
        };
        let by_id = build_apps_by_id(&store.catalog.full_merged_catalog_apps);

        let mut rows: Vec<(String, String)> = Vec::new();
        for pick in page
            .hero
            .iter()
            .chain(page.shelves.iter().flat_map(|s| s.items.iter()))
        {
            let resolved = by_id
                .get(&canonical_lookup_id(&pick.app.core.id))
                .unwrap_or(&pick.app);
            let icon = resolved.core.icon.trim();
            if !icon.is_empty() {
                rows.push((resolved.core.id.clone(), icon.to_string()));
            }
        }
        for recent in store
            .platform_filtered_recent_apps()
            .into_iter()
            .take(RECENT_SECTION_MAX)
        {
            let icon = recent.core.icon.trim();
            if !icon.is_empty() {
                rows.push((recent.core.id.clone(), icon.to_string()));
            }
        }
        if rows.is_empty() {
            return;
        }
        icon_store.update(cx, |ic, cx| ic.queue_row_icons(&rows, cx));
    }

    fn save_interests(&mut self, cx: &mut Context<Self>) {
        if self.selected_interests.is_empty() {
            self.interest_empty_error = true;
            cx.notify();
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.interest_saving = true;
        self.interest_empty_error = false;
        cx.notify();

        let cats = crate::components::ordered_categories(&self.selected_interests);
        spawn_core(
            cx,
            async move { core.social().save_interest_seeds(cats) },
            |this, res, cx| {
                this.interest_saving = false;
                match res {
                    Ok(()) => {
                        let (_, allowed_ids, _) =
                            Self::read_route_and_allowed(this.app_store.read(cx));
                        this.trigger_fetch(allowed_ids, cx);
                    }
                    Err(_) => {
                        let msg = t(Locale::current(cx), "featured.interest.failed").to_string();
                        this.app_store.update(cx, |s, cx| {
                            s.emit_toast(msg, NoticeTone::Error, cx);
                        });
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    fn is_pick_visible(&self, pick: &FeaturedPick) -> bool {
        let key = canonical_lookup_id(&pick.app.core.id);
        if self.dismissed_app_ids.contains(&key) {
            return false;
        }
        let cat = pick.app.core.category.trim().to_ascii_lowercase();
        !self.dismissed_categories.contains(&cat)
    }

    fn is_shelf_visible(&self, shelf: &FeaturedShelf) -> bool {
        if let Some(cat) = shelf.category.as_deref() {
            if self
                .dismissed_categories
                .contains(&cat.trim().to_ascii_lowercase())
            {
                return false;
            }
        }
        shelf.items.iter().any(|p| self.is_pick_visible(p))
    }

    fn resolve_row(
        pick: &FeaturedPick,
        apps_by_id: &HashMap<String, AppSummary>,
        catalog_ids: &HashSet<String>,
        local_lookup: &[AppSummary],
    ) -> AppSummary {
        let key = canonical_lookup_id(&pick.app.core.id);
        let base = apps_by_id.get(&key).unwrap_or(&pick.app);
        annotate_is_cataloged(base, catalog_ids, local_lookup)
    }

    fn shelf_header(
        shelf: &FeaturedShelf,
        personalized: bool,
        locale: Locale,
        apps_by_id: &HashMap<String, AppSummary>,
    ) -> ShelfHeaderTuple {
        match shelf.kind {
            ShelfKind::BecauseYou => {
                let seed_name =
                    seed_display_name(shelf.seed_id.as_deref().unwrap_or(""), apps_by_id);
                let rel = shelf.seed_relation.unwrap_or(SeedRelation::Favorite);
                (
                    YeziIcon::Sparkles,
                    seed_phrase(locale, rel, &seed_name),
                    None,
                    None,
                )
            }
            ShelfKind::CategoryPick => {
                let cat_id = shelf.category.as_deref().unwrap_or("");
                let cat_label = category_name(locale, cat_id);
                let title = if personalized {
                    t_args(
                        locale,
                        "featured.shelf.category_for_you",
                        &[("category", &cat_label)],
                    )
                } else {
                    t_args(
                        locale,
                        "featured.shelf.category_editorial",
                        &[("category", &cat_label)],
                    )
                };
                let action = (!cat_id.trim().is_empty()).then(|| {
                    (
                        t(locale, "featured.shelf.open_category").to_string(),
                        Some(cat_id.to_string()),
                    )
                });
                (YeziIcon::LayoutGrid, title, None, action)
            }
            ShelfKind::Explore => (
                YeziIcon::Compass,
                t(locale, "featured.shelf.explore").to_string(),
                Some(t(locale, "featured.shelf.explore_desc").to_string()),
                None,
            ),
            ShelfKind::Fresh => (
                YeziIcon::Clock,
                t(locale, "featured.shelf.fresh").to_string(),
                None,
                Some((t(locale, "featured.shelf.view_all").to_string(), None)),
            ),
        }
    }
}
