//! 精选页（`FeaturedView`）：基于本地亲和度画像的 `HeroBanner`、冷启动 `InterestPicker`、
//! 可解释推荐货架、`FeedbackMenu` 负反馈与 `RecentStrip` 最近浏览条。

pub mod feedback_menu;
pub mod hero_banner;
pub mod interest_picker;
pub mod reasons;
pub mod recent_strip;
pub mod shelf_card;

pub use feedback_menu::FeedbackMenu;
pub use hero_banner::{pick_hero_peers, HeroBanner, HERO_PEER_MAX, HERO_VISUAL_MIN_WIDTH};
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
use crate::stores::icon_store::{is_local_image_path, is_remote_http_url, AdmitIconHitArgs};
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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use yezi_core::db::FeedbackScope;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::github::featured::{
    FeaturedPage, FeaturedPick, FeaturedShelf, ProfileState, ShelfKind,
};
use yezi_core::models::AppSummary;

const ALLOWED_IDS_DEBOUNCE_MS: u64 = 250;

static SEED_COUNTER: AtomicU32 = AtomicU32::new(1);

/// 生成 32 位精选访问种子（同一次访问内保持确定性稳定，下次进入或「换一批」轮换）。
pub fn next_visit_seed() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_nanos() & 0xFFFF_FFFF) as u32)
        .unwrap_or(0x9E37_79B9);
    let seq = SEED_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut x = nanos ^ seq.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

/// 在上一批种子的基础上生成一个必然不同的新 32 位种子。
pub fn rotate_visit_seed(prev: u32) -> u32 {
    let candidate = next_visit_seed();
    if candidate == prev {
        prev.wrapping_add(1)
    } else {
        candidate
    }
}

type ShelfHeaderAction = (String, Option<String>);
type ShelfHeaderTuple = (YeziIcon, String, Option<String>, Option<ShelfHeaderAction>);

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
        icon_store.update(cx, |ic, cx| {
            let mut remote: Vec<(&str, &str)> = Vec::new();
            for (id, icon) in &rows {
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

        let cats: Vec<String> = self.selected_interests.iter().cloned().collect();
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
                let rel = shelf
                    .seed_relation
                    .unwrap_or(yezi_core::github::affinity::SeedRelation::Favorite);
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

impl Render for FeaturedView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let (platform_empty, filtered_apps, recent_rows, apps_by_id, catalog_ids, local_lookup) = {
            let store = self.app_store.read(cx);
            let filtered = store.catalog_platform_filtered_apps();
            let plat_empty = store.platform_filter.is_empty()
                || (store.is_startup_loaded() && filtered.is_empty());
            let by_id = build_apps_by_id(&filtered);
            let cat_ids = build_catalog_id_set(&store.catalog.full_catalog_apps);
            let locals = store.catalog.local_library_summaries.clone();
            let recents: Vec<AppSummary> = store
                .platform_filtered_recent_apps()
                .into_iter()
                .take(RECENT_SECTION_MAX)
                .map(|r| {
                    let key = canonical_lookup_id(&r.core.id);
                    let base = by_id.get(&key).cloned().unwrap_or(r);
                    annotate_is_cataloged(&base, &cat_ids, &locals)
                })
                .collect();
            (plat_empty, filtered, recents, by_id, cat_ids, locals)
        };

        if platform_empty {
            let store_reset = self.app_store.clone();
            return v_flex()
                .id("featured-filter-empty")
                .w_full()
                .pt(px(24.0))
                .child(
                    FilterEmptyState::new(
                        "featured-platform-reset",
                        t(locale, "featured.empty_title").to_string(),
                        t(locale, "featured.reset_device_filter").to_string(),
                        move |_, _, cx| {
                            store_reset.update(cx, |s, cx| s.reset_platform_filter(cx));
                        },
                    )
                    .icon(YeziIcon::Search)
                    .description(t(locale, "featured.empty_desc").to_string()),
                )
                .into_any_element();
        }

        let state = self
            .page
            .as_ref()
            .map(|p| p.profile_state)
            .unwrap_or(ProfileState::Off);
        let personalized = matches!(state, ProfileState::Warm | ProfileState::Rich);
        let show_picker = state == ProfileState::Cold && !self.picker_skipped;

        let hero_slots: &[FeaturedPick] = if show_picker {
            &[]
        } else {
            self.page.as_ref().map(|p| p.hero.as_slice()).unwrap_or(&[])
        };
        let main_hero = hero_slots.first().filter(|p| self.is_pick_visible(p));
        let side_hero: Vec<&FeaturedPick> = hero_slots
            .iter()
            .skip(1)
            .filter(|p| self.is_pick_visible(p))
            .collect();
        let has_any_hero = main_hero.is_some() || !side_hero.is_empty();

        let visible_shelves: Vec<&FeaturedShelf> = self
            .page
            .as_ref()
            .map(|p| {
                p.shelves
                    .iter()
                    .filter(|s| self.is_shelf_visible(s))
                    .collect()
            })
            .unwrap_or_default();

        let hero_title: SharedString = if personalized {
            t(locale, "featured.hero_title").into()
        } else {
            t(locale, "featured.hero_title_editorial").into()
        };

        let store_for_settings = self.app_store.clone();
        let store_for_recent = self.app_store.clone();

        let off_banner = (self.page.is_some()
            && state == ProfileState::Off
            && !self.off_hint_closed)
            .then(|| {
                StatusBanner::new(
                    NoticeTone::Info,
                    t(locale, "featured.status.off").to_string(),
                )
                .icon(YeziIcon::Lock)
                .actions([
                    Button::new("featured-turn-on-affinity")
                        .secondary()
                        .xsmall()
                        .compact()
                        .label(t(locale, "featured.status.turn_on").to_string())
                        .on_click(move |_, _, cx| {
                            store_for_settings.update(cx, |s, cx| {
                                s.navigate_with_focus(
                                    ViewType::Settings,
                                    Some(ViewFocus::SettingsAffinity),
                                    cx,
                                );
                            });
                        }),
                    Button::new("featured-dismiss-off-hint")
                        .ghost()
                        .xsmall()
                        .compact()
                        .icon(Icon::new(YeziIcon::X).size(px(12.0)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.off_hint_closed = true;
                            cx.notify();
                        })),
                ])
            });

        let picker_card = show_picker.then(|| {
            let view_toggle = cx.entity().downgrade();
            let view_save = cx.entity().downgrade();
            let view_skip = cx.entity().downgrade();
            InterestPicker::new(
                self.selected_interests.clone(),
                self.interest_empty_error,
                self.interest_saving,
                move |cat, _, cx| {
                    let cat_owned = cat.to_string();
                    let _ = view_toggle.update(cx, |this, cx| {
                        this.interest_empty_error = false;
                        if !this.selected_interests.remove(&cat_owned) {
                            this.selected_interests.insert(cat_owned);
                        }
                        cx.notify();
                    });
                },
                move |_, cx| {
                    let _ = view_save.update(cx, |this, cx| {
                        this.save_interests(cx);
                    });
                },
                move |_, cx| {
                    let _ = view_skip.update(cx, |this, cx| {
                        this.picker_skipped = true;
                        cx.notify();
                    });
                },
            )
        });

        let skeleton_banner = (self.page.is_none() && self.loading).then(|| {
            v_flex()
                .id("featured-skeleton")
                .w_full()
                .p(px(20.0))
                .gap(px(10.0))
                .rounded(theme.radii.xl)
                .border_1()
                .border_color(palette.border_default)
                .bg(palette.bg_card)
                .child(skeleton_box(px(140.0).into(), px(14.0).into(), cx))
                .child(skeleton_box(px(280.0).into(), px(22.0).into(), cx))
                .child(skeleton_box(px(420.0).into(), px(16.0).into(), cx))
        });

        let error_card = (self.page.is_none() && !self.loading && self.failed).then(|| {
            let view_retry = cx.entity().downgrade();
            EmptyState::new()
                .icon(YeziIcon::AlertTriangle)
                .warning_icon(true)
                .title(t(locale, "latest.list_error").to_string())
                .action(
                    Button::new("featured-retry")
                        .secondary()
                        .small()
                        .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.0)))
                        .label(t(locale, "latest.retry").to_string())
                        .on_click(move |_, _, cx| {
                            let _ = view_retry.update(cx, |this, cx| {
                                this.rotate_batch(cx);
                            });
                        }),
                )
        });

        let view_for_rotate = cx.entity().downgrade();
        let top_toolbar = self.page.is_some().then(|| {
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Icon::new(YeziIcon::Sparkles)
                                .size(px(16.0))
                                .text_color(palette.brand_primary),
                        )
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.lg)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(hero_title.clone()),
                        ),
                )
                .child(
                    Button::new("featured-rotate-batch")
                        .ghost()
                        .xsmall()
                        .compact()
                        .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
                        .label(t(locale, "featured.refresh_batch").to_string())
                        .on_click(move |_, _, cx| {
                            let _ = view_for_rotate.update(cx, |this, cx| {
                                this.rotate_batch(cx);
                            });
                        }),
                )
        });

        let main_hero_el = main_hero.map(|pick| {
            let row = Self::resolve_row(pick, &apps_by_id, &catalog_ids, &local_lookup);
            let peers = pick_hero_peers(&row, &filtered_apps);
            let reason = format_reasons(locale, &pick.reasons, &apps_by_id);
            let view_dismiss = cx.entity().downgrade();
            HeroBanner::new(
                SharedString::from(format!("featured-hero-{}", row.core.id)),
                row,
                hero_title.clone(),
                peers,
                self.app_store.clone(),
            )
            .reason_text(reason)
            .on_dismiss(move |app, scope, _, cx| {
                let _ = view_dismiss.update(cx, |this, cx| {
                    this.dismiss_pick(app, scope, cx);
                });
            })
        });

        let side_hero_grid = (!side_hero.is_empty()).then(|| {
            let cards: Vec<AnyElement> = side_hero
                .iter()
                .enumerate()
                .map(|(ix, pick)| {
                    let row = Self::resolve_row(pick, &apps_by_id, &catalog_ids, &local_lookup);
                    let reason = format_reasons(locale, &pick.reasons, &apps_by_id);
                    let view_dismiss = cx.entity().downgrade();
                    ShelfCard::new(
                        SharedString::from(format!("hero-side-{ix}-{}", row.core.id)),
                        row,
                        self.app_store.clone(),
                    )
                    .reason_text(reason)
                    .on_dismiss(move |app, scope, _, cx| {
                        let _ = view_dismiss.update(cx, |this, cx| {
                            this.dismiss_pick(app, scope, cx);
                        });
                    })
                    .into_any_element()
                })
                .collect();
            FeaturedCardGrid::new("featured-hero-side-grid", cards)
                .variant(FeaturedGridVariant::Pair)
        });

        let shelf_elements: Vec<AnyElement> = visible_shelves
            .into_iter()
            .enumerate()
            .filter_map(|(s_idx, shelf)| {
                let cards: Vec<AnyElement> = shelf
                    .items
                    .iter()
                    .filter(|p| self.is_pick_visible(p))
                    .take(SHELF_CARD_MAX)
                    .enumerate()
                    .map(|(c_idx, pick)| {
                        let row = Self::resolve_row(pick, &apps_by_id, &catalog_ids, &local_lookup);
                        let reason = format_reasons(locale, &pick.reasons, &apps_by_id);
                        let view_dismiss = cx.entity().downgrade();
                        ShelfCard::new(
                            SharedString::from(format!("shelf-{s_idx}-{c_idx}-{}", row.core.id)),
                            row,
                            self.app_store.clone(),
                        )
                        .reason_text(reason)
                        .on_dismiss(move |app, scope, _, cx| {
                            let _ = view_dismiss.update(cx, |this, cx| {
                                this.dismiss_pick(app, scope, cx);
                            });
                        })
                        .into_any_element()
                    })
                    .collect();
                if cards.is_empty() {
                    return None;
                }

                let (icon, title, subtitle, action_opt) =
                    Self::shelf_header(shelf, personalized, locale, &apps_by_id);
                let store_action = self.app_store.clone();
                let action_btn = action_opt.map(|(label, cat_opt)| {
                    Button::new(SharedString::from(format!("shelf-action-{s_idx}")))
                        .ghost()
                        .xsmall()
                        .compact()
                        .label(label)
                        .icon(Icon::new(YeziIcon::ArrowRight).size(px(12.0)))
                        .on_click(move |_, _, cx| {
                            store_action.update(cx, |s, cx| {
                                if let Some(cat) = &cat_opt {
                                    s.open_category(cat.clone(), cx);
                                } else {
                                    s.navigate(ViewType::Latest, cx);
                                }
                            });
                        })
                });

                Some(
                    v_flex()
                        .id(SharedString::from(format!("featured-shelf-{s_idx}")))
                        .w_full()
                        .gap(px(10.0))
                        .child(
                            v_flex()
                                .w_full()
                                .gap(px(2.0))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    Icon::new(icon)
                                                        .size(px(15.0))
                                                        .text_color(palette.text_primary),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(palette.text_primary)
                                                        .text_size(theme.typography.md)
                                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                        .child(title),
                                                ),
                                        )
                                        .when_some(action_btn, |this, btn| this.child(btn)),
                                )
                                .when_some(subtitle, |this, sub| {
                                    this.child(
                                        div()
                                            .text_color(palette.text_tertiary)
                                            .text_size(theme.typography.xs)
                                            .child(sub),
                                    )
                                }),
                        )
                        .child(FeaturedCardGrid::new(
                            SharedString::from(format!("featured-shelf-grid-{s_idx}")),
                            cards,
                        ))
                        .into_any_element(),
                )
            })
            .collect();

        v_flex()
            .id("featured-view")
            .w_full()
            .gap(px(20.0))
            .when_some(off_banner, |this, banner| this.child(banner))
            .when_some(top_toolbar, |this, bar| this.child(bar))
            .when_some(picker_card, |this, picker| this.child(picker))
            .when_some(skeleton_banner, |this, skel| this.child(skel))
            .when_some(error_card, |this, err| this.child(err))
            .when(has_any_hero, |this| {
                this.child(
                    v_flex()
                        .w_full()
                        .gap(px(12.0))
                        .when_some(main_hero_el, |this, hero| this.child(hero))
                        .when_some(side_hero_grid, |this, grid| this.child(grid)),
                )
            })
            .children(shelf_elements)
            .when(!recent_rows.is_empty(), |this| {
                this.child(RecentStrip::new(recent_rows, store_for_recent))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{size, AppContext as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::events::CoreEvent;
    use yezi_core::github::affinity::{Reason, SeedRelation};
    use yezi_core::models::AppCore;
    use yezi_core::runtime::BootstrapOptions;

    fn sample_summary(id: &str, name: &str, category: &str, platforms: Vec<&str>) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: name.to_string(),
                description_en: Some(format!("English {name}")),
                owner: id.split('/').next().unwrap_or("acme").to_string(),
                repo: id.split('/').nth(1).unwrap_or("app").to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: format!("{name} 中文简介"),
                stars: 500,
                forks: 20,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: category.to_string(),
                category_name: category.to_string(),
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

    #[test]
    fn six_featured_reasons_format_in_both_locales() {
        let mut by_id = HashMap::new();
        by_id.insert(
            "acme/zed".to_string(),
            sample_summary("acme/zed", "Zed", "dev", vec!["macos"]),
        );

        let reasons = vec![
            Reason::Seed {
                seed_id: "acme/zed".to_string(),
                relation: SeedRelation::Favorite,
            },
            Reason::Category {
                category: "dev".to_string(),
            },
            Reason::Owner {
                owner: "astral-sh".to_string(),
            },
            Reason::Keywords {
                tokens: vec!["rust".to_string(), "editor".to_string()],
            },
            Reason::Explore {
                category: "graphics".to_string(),
            },
            Reason::Fresh {
                added_at: "2026-12-01".to_string(),
            },
        ];

        let zh = format_reasons(Locale::ZhCn, &reasons, &by_id).unwrap();
        assert!(zh.contains("因为你收藏了 Zed"));
        assert!(zh.contains("开发工具"));
        assert!(zh.contains("astral-sh"));
        assert!(zh.contains("rust / editor"));
        assert!(zh.contains("图形设计"));
        assert!(!zh.contains("2026-12-01"));

        let en = format_reasons(Locale::EnUs, &reasons, &by_id).unwrap();
        assert!(en.contains("Because you saved Zed"));
        assert!(en.contains("Development"));
        assert!(en.contains("astral-sh"));
        assert!(en.contains("rust / editor"));
        assert!(en.contains("Design"));
        assert!(!en.contains("2026-12-01"));

        assert_eq!(
            format_reasons(
                Locale::ZhCn,
                &[Reason::Fresh {
                    added_at: "2026-12-01".to_string()
                }],
                &by_id
            ),
            None
        );
    }

    #[test]
    fn visit_seed_rotates_to_distinct_u32() {
        let s1 = next_visit_seed();
        let s2 = rotate_visit_seed(s1);
        assert_ne!(s1, s2);
    }

    #[test]
    fn shelf_size_matches_core_constant() {
        assert_eq!(SHELF_CARD_MAX, yezi_core::github::featured::SHELF_SIZE);
    }

    #[gpui::test]
    fn featured_view_tracks_recent_views_and_detail_stack_for_recent_strip(
        cx: &mut TestAppContext,
    ) {
        let (store, view) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let mut view_slot = None;
            let st_win = store.clone();
            cx.open_window(Default::default(), |window, cx| {
                let v = cx.new(|cx| FeaturedView::new(st_win, window, cx));
                view_slot = Some(v.clone());
                cx.new(|cx| Root::new(v, window, cx))
            })
            .unwrap();
            (store, view_slot.unwrap())
        });

        store.update(cx, |s, cx| {
            s.catalog
                .set_recently_viewed(vec![yezi_core::services::history::RecentlyViewedApp {
                    summary: sample_summary("acme/a", "App A", "dev", vec!["windows"]),
                    viewed_at: 5,
                }]);
            cx.notify();
        });
        cx.run_until_parked();
        cx.read(|cx| assert_eq!(view.read(cx).recent_sig, "acme/a@5"));

        store.update(cx, |s, cx| {
            s.replace_or_open_app_detail("acme/b".to_string(), false, cx);
        });
        cx.run_until_parked();
        cx.read(|cx| assert_eq!(view.read(cx).detail_sig, "acme/b"));
    }

    #[gpui::test]
    fn featured_view_cold_picker_filter_empty_dismiss_and_affinity_refresh(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();

        let (store, view, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.catalog.set_full_catalog_apps(vec![
                    sample_summary("acme/a", "App A", "dev", vec!["windows"]),
                    sample_summary("acme/b", "App B", "dev", vec!["windows"]),
                    sample_summary("acme/c", "App C", "media", vec!["windows"]),
                ]);
                cx.notify();
            });

            let mut view_slot = None;
            let st_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let v = cx.new(|cx| FeaturedView::new(st_win, window, cx));
                    view_slot = Some(v.clone());
                    cx.new(|cx| Root::new(v, window, cx))
                })
                .unwrap();
            (store, view_slot.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.0), px(800.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // 1. Cold state renders InterestPicker without crashing
        let cold_page = FeaturedPage {
            profile_state: ProfileState::Cold,
            hero: vec![],
            shelves: vec![FeaturedShelf {
                kind: ShelfKind::CategoryPick,
                seed_id: None,
                seed_relation: None,
                category: Some("dev".to_string()),
                items: vec![
                    FeaturedPick {
                        app: sample_summary("acme/a", "App A", "dev", vec!["windows"]),
                        reasons: vec![Reason::Category {
                            category: "dev".to_string(),
                        }],
                    },
                    FeaturedPick {
                        app: sample_summary("acme/b", "App B", "dev", vec!["windows"]),
                        reasons: vec![],
                    },
                ],
            }],
        };
        view.update(&mut vcx, |v, cx| {
            v.set_page_for_test(cold_page, cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.page().unwrap().profile_state, ProfileState::Cold);
            assert!(!v.picker_skipped);
        });

        // 2. Dismiss app & category immediately removes picks locally
        let app_a = sample_summary("acme/a", "App A", "dev", vec!["windows"]);
        let app_b = sample_summary("acme/b", "App B", "dev", vec!["windows"]);
        view.update(&mut vcx, |v, cx| {
            v.dismiss_pick(&app_a, FeedbackScope::App, cx);
            assert!(!v.is_pick_visible(&FeaturedPick {
                app: app_a.clone(),
                reasons: vec![],
            }));
            v.dismiss_pick(&app_b, FeedbackScope::Category, cx);
            assert!(!v.is_pick_visible(&FeaturedPick {
                app: app_b.clone(),
                reasons: vec![],
            }));
        });

        // 3. CoreEvent::AffinityUpdated triggers featured page refresh
        let fetches_before = cx.read(|cx| view.read(cx).fetch_count());
        store.update(&mut vcx, |s, cx| {
            s.handle_core_event(&CoreEvent::AffinityUpdated, cx);
        });
        cx.run_until_parked();
        let fetches_after = cx.read(|cx| view.read(cx).fetch_count());
        assert!(
            fetches_after > fetches_before,
            "AffinityUpdated must trigger featured refresh ({fetches_before} -> {fetches_after})"
        );

        // 4. Empty selected_platforms switches to FilterEmptyState cleanly
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(BTreeSet::new(), cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}
