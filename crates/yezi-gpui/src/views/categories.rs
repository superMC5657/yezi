//! 分类浏览视图（`CategoriesView`）：10 大官方功能分类大厅与单分类分页子页。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    featured_grid_columns, AppCard, AppIconFrame, AppIconFrameSize, AppRowList, CountBadge,
    FeaturedGridVariant, FilterEmptyState, StatusBanner,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::icon_store::{is_local_image_path, is_remote_http_url, AdmitIconHitArgs};
use crate::stores::{
    build_apps_by_id, select_platform_counts, AppEvent, AppStore, PlatformCounts, ViewType,
};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::views::latest::allowed_ids_for_store;
use gpui::{
    canvas, div, prelude::FluentBuilder as _, px, relative, AnyElement, App, Context, Entity,
    InteractiveElement as _, IntoElement, ListSizingBehavior, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

pub const CATEGORY_APPS_PER_PAGE: u32 = 20;
const PREVIEW_APPS_PER_CATEGORY: usize = 3;

#[derive(Debug, Clone, Copy)]
pub struct CategoryMeta {
    pub id: &'static str,
    pub icon: YeziIcon,
    pub name_key: &'static str,
    pub desc_key: &'static str,
}

/// 官方 10 大功能分类（与 `CONTEXT.md` 及基线 `CategoriesView.tsx` 对齐）。
pub const CATEGORY_DEFINITIONS: [CategoryMeta; 10] = [
    CategoryMeta {
        id: "dev",
        icon: YeziIcon::Code2,
        name_key: "categories.cat_dev_name",
        desc_key: "categories.cat_dev_desc",
    },
    CategoryMeta {
        id: "media",
        icon: YeziIcon::Music,
        name_key: "categories.cat_media_name",
        desc_key: "categories.cat_media_desc",
    },
    CategoryMeta {
        id: "office",
        icon: YeziIcon::FileText,
        name_key: "categories.cat_office_name",
        desc_key: "categories.cat_office_desc",
    },
    CategoryMeta {
        id: "security",
        icon: YeziIcon::ShieldCheck,
        name_key: "categories.cat_security_name",
        desc_key: "categories.cat_security_desc",
    },
    CategoryMeta {
        id: "graphics",
        icon: YeziIcon::Palette,
        name_key: "categories.cat_graphics_name",
        desc_key: "categories.cat_graphics_desc",
    },
    CategoryMeta {
        id: "network",
        icon: YeziIcon::Network,
        name_key: "categories.cat_network_name",
        desc_key: "categories.cat_network_desc",
    },
    CategoryMeta {
        id: "system",
        icon: YeziIcon::Cpu,
        name_key: "categories.cat_system_name",
        desc_key: "categories.cat_system_desc",
    },
    CategoryMeta {
        id: "reading",
        icon: YeziIcon::BookOpen,
        name_key: "categories.cat_reading_name",
        desc_key: "categories.cat_reading_desc",
    },
    CategoryMeta {
        id: "ops",
        icon: YeziIcon::Terminal,
        name_key: "categories.cat_ops_name",
        desc_key: "categories.cat_ops_desc",
    },
    CategoryMeta {
        id: "games",
        icon: YeziIcon::Gamepad2,
        name_key: "categories.cat_games_name",
        desc_key: "categories.cat_games_desc",
    },
];

pub fn match_category(app: &AppSummary, category: &str) -> bool {
    let c = category.trim().to_ascii_lowercase();
    app.core.category.trim().to_ascii_lowercase() == c
        || app.core.category_name.trim().to_ascii_lowercase() == c
}

#[derive(Debug, Clone)]
pub struct CategoryStat {
    pub meta: CategoryMeta,
    pub count: usize,
    pub preview_apps: Vec<AppSummary>,
}

pub fn compute_category_stats(filtered_apps: &[AppSummary]) -> (Vec<CategoryStat>, usize, usize) {
    let mut max_count = 0usize;
    let mut total_count = 0usize;
    let entries = CATEGORY_DEFINITIONS
        .iter()
        .map(|&meta| {
            let mut matched: Vec<AppSummary> = filtered_apps
                .iter()
                .filter(|a| match_category(a, meta.id))
                .cloned()
                .collect();
            let count = matched.len();
            total_count += count;
            if count > max_count {
                max_count = count;
            }
            matched.sort_by(|a, b| {
                b.core
                    .stars
                    .cmp(&a.core.stars)
                    .then_with(|| a.core.id.cmp(&b.core.id))
            });
            matched.truncate(PREVIEW_APPS_PER_CATEGORY);
            CategoryStat {
                meta,
                count,
                preview_apps: matched,
            }
        })
        .collect();
    (entries, max_count, total_count)
}

/// 大厅 Bento 行切分：每行 `cols` 张，余数（`n % cols`）放在首行加宽展示，避免末行留空槽。
/// 4 列 × 10 张 → `[2, 4, 4]`（对应 12 栅格中 6+6 / 3+3+3+3 跨度）。
pub fn bento_row_sizes(n: usize, cols: usize) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let cols = cols.max(1);
    let rem = n % cols;
    let mut rows = Vec::with_capacity(n.div_ceil(cols));
    if rem > 0 {
        rows.push(rem);
    }
    rows.extend(std::iter::repeat_n(cols, n / cols));
    rows
}

pub struct CategoriesView {
    app_store: Entity<AppStore>,
    selected_category: Option<String>,
    paged_ids: Vec<String>,
    has_more: bool,
    loading: bool,
    error: bool,
    matched_ids: Option<Vec<String>>,
    next_page: u32,
    gen_seq: u64,
    last_allowed_sig: String,
    was_route_active: bool,
    last_reported_counts: Option<Option<PlatformCounts>>,
    _subscriptions: Vec<Subscription>,
}

impl CategoriesView {
    pub fn new(app_store: Entity<AppStore>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub_store = cx.observe(&app_store, |this, store, cx| {
            this.on_store_changed(store, cx);
        });
        let sub_ev = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| match event {
            AppEvent::CatalogSynced => {
                let is_active = this.app_store.read(cx).current_view() == ViewType::Categories;
                if is_active && this.selected_category.is_some() {
                    this.reset_and_fetch(cx);
                }
            }
            AppEvent::ViewNearBottom { view } if *view == ViewType::Categories => {
                this.on_near_bottom(cx);
            }
            _ => {}
        });

        let (is_active, initial_cat, sig) = {
            let mut focus_cat = None;
            let active = {
                let s = app_store.read(cx);
                s.current_view() == ViewType::Categories
            };
            if active {
                focus_cat = app_store.update(cx, |s, _| s.navigation.category_focus.take());
            }
            let (_, sig) = allowed_ids_for_store(app_store.read(cx));
            (active, focus_cat, sig)
        };

        let mut view = Self {
            app_store,
            selected_category: initial_cat,
            paged_ids: Vec::new(),
            has_more: false,
            loading: false,
            error: false,
            matched_ids: None,
            next_page: 2,
            gen_seq: 0,
            last_allowed_sig: sig,
            was_route_active: is_active,
            last_reported_counts: None,
            _subscriptions: vec![sub_store, sub_ev],
        };

        if is_active {
            if view.selected_category.is_some() {
                view.reset_and_fetch(cx);
            } else {
                view.sync_sidebar_counts(cx);
                view.queue_visible_icons(cx);
            }
        }
        view
    }

    pub fn selected_category(&self) -> Option<&str> {
        self.selected_category.as_deref()
    }

    pub fn select_category(&mut self, category: Option<String>, cx: &mut Context<Self>) {
        let normalized = category
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty());
        if self.selected_category == normalized {
            // 同分类重入（如离页后经 `category_focus` 再次进入）：侧栏计数槽可能已被其他视图覆盖。
            self.sync_sidebar_counts(cx);
            return;
        }
        self.selected_category = normalized;
        if self.selected_category.is_some() {
            self.reset_and_fetch(cx);
        } else {
            self.reset_to_hall_state();
            self.sync_sidebar_counts(cx);
            self.queue_visible_icons(cx);
            cx.notify();
        }
    }

    /// 清空单分类分页态并作废在途请求，回到大厅。
    fn reset_to_hall_state(&mut self) {
        self.selected_category = None;
        self.gen_seq = self.gen_seq.wrapping_add(1);
        self.paged_ids.clear();
        self.matched_ids = None;
        self.next_page = 2;
        self.has_more = false;
        self.loading = false;
        self.error = false;
    }

    pub fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.selected_category.is_none() || self.loading || !self.has_more {
            return;
        }
        let page = self.next_page.max(2);
        self.request_page(page, self.gen_seq, cx);
    }

    pub fn retry(&mut self, cx: &mut Context<Self>) {
        if self.selected_category.is_none() || self.loading {
            return;
        }
        let page = if self.paged_ids.is_empty() {
            1
        } else {
            self.next_page.max(2)
        };
        self.request_page(page, self.gen_seq, cx);
    }

    pub fn on_near_bottom(&mut self, cx: &mut Context<Self>) {
        if self.selected_category.is_some() && !self.loading && !self.error && self.has_more {
            self.load_more(cx);
        }
    }

    fn reset_and_fetch(&mut self, cx: &mut Context<Self>) {
        self.gen_seq = self.gen_seq.wrapping_add(1);
        let gen = self.gen_seq;
        self.paged_ids.clear();
        self.matched_ids = None;
        self.next_page = 2;
        self.has_more = false;
        self.error = false;
        self.sync_sidebar_counts(cx);
        if self.selected_category.is_some() {
            self.request_page(1, gen, cx);
        }
    }

    fn request_page(&mut self, page: u32, gen: u64, cx: &mut Context<Self>) {
        let Some(cat) = self.selected_category.clone() else {
            return;
        };
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            self.loading = false;
            cx.notify();
            return;
        };
        let (allowed_ids, sig) = allowed_ids_for_store(self.app_store.read(cx));
        self.last_allowed_sig = sig;
        self.loading = true;
        self.error = false;
        cx.notify();
        spawn_core(
            cx,
            async move {
                core.catalog().get_category_apps(
                    &cat,
                    Some(page),
                    Some(CATEGORY_APPS_PER_PAGE),
                    Some(allowed_ids),
                )
            },
            move |this, res, cx| {
                if this.gen_seq != gen {
                    return;
                }
                this.loading = false;
                match res {
                    Ok(feed) => {
                        let mut seen: HashSet<String> = this.paged_ids.iter().cloned().collect();
                        for item in &feed.items {
                            let key = canonical_lookup_id(&item.core.id);
                            if seen.insert(key.clone()) {
                                this.paged_ids.push(key);
                            }
                        }
                        if let Some(m) = feed.matched_ids {
                            this.matched_ids = Some(m);
                        }
                        if page >= this.next_page {
                            this.next_page = page + 1;
                        }
                        this.has_more = feed.has_more;
                        this.error = false;
                        this.sync_sidebar_counts(cx);
                        this.queue_visible_icons(cx);
                    }
                    Err(_) => {
                        this.error = true;
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn sync_sidebar_counts(&mut self, cx: &mut Context<Self>) {
        let next_counts: Option<PlatformCounts> = if let Some(cat) = &self.selected_category {
            let s = self.app_store.read(cx);
            let rows: Vec<AppSummary> = if let Some(matched) = self.matched_ids.as_deref() {
                let matched_set: HashSet<String> =
                    matched.iter().map(|id| canonical_lookup_id(id)).collect();
                s.catalog
                    .full_merged_catalog_apps
                    .iter()
                    .filter(|a| matched_set.contains(&canonical_lookup_id(&a.core.id)))
                    .cloned()
                    .collect()
            } else {
                s.catalog
                    .full_merged_catalog_apps
                    .iter()
                    .filter(|a| match_category(a, cat))
                    .cloned()
                    .collect()
            };
            Some(select_platform_counts(
                &rows,
                &s.platform_filter.resolved_other_ids,
            ))
        } else {
            None
        };

        if self.last_reported_counts != Some(next_counts) {
            self.last_reported_counts = Some(next_counts);
            self.app_store.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Categories, next_counts, cx);
            });
        }
    }

    fn queue_visible_icons(&self, cx: &mut App) {
        let s = self.app_store.read(cx);
        let Some(icon_store) = s.icon_store() else {
            return;
        };
        let filtered = s.catalog_platform_filtered_apps();
        let to_queue: Vec<(String, String)> = if self.selected_category.is_some() {
            let by_id = build_apps_by_id(&filtered);
            self.paged_ids
                .iter()
                .filter_map(|id| by_id.get(id))
                .filter(|a| !a.core.icon.trim().is_empty())
                .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
                .collect()
        } else {
            let (entries, _, _) = compute_category_stats(&filtered);
            entries
                .into_iter()
                .flat_map(|e| e.preview_apps.into_iter())
                .filter(|a| !a.core.icon.trim().is_empty())
                .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
                .collect()
        };
        if to_queue.is_empty() {
            return;
        }
        icon_store.update(cx, |ic, cx| {
            let mut remote: Vec<(&str, &str)> = Vec::new();
            for (id, icon) in &to_queue {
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

    fn on_store_changed(&mut self, store: Entity<AppStore>, cx: &mut Context<Self>) {
        let (is_active, sig, has_focus) = {
            let s = store.read(cx);
            let (_, sig) = allowed_ids_for_store(s);
            (
                s.current_view() == ViewType::Categories,
                sig,
                s.navigation.category_focus.is_some(),
            )
        };
        let became_active = !self.was_route_active && is_active;
        let left_route = self.was_route_active && !is_active;
        self.was_route_active = is_active;

        if !is_active {
            self.last_reported_counts = None;
            if left_route && self.selected_category.is_some() {
                // 离页回大厅：下次从侧栏进入展示大厅，深链/货架入口经 `category_focus` 重新选中。
                self.reset_to_hall_state();
            }
            return;
        }

        if has_focus {
            let focus = store.update(cx, |s, _| s.navigation.category_focus.take());
            if let Some(cat) = focus {
                self.select_category(Some(cat), cx);
                return;
            }
        }

        if became_active {
            if self.selected_category.is_some() {
                self.reset_and_fetch(cx);
            } else {
                self.sync_sidebar_counts(cx);
                self.queue_visible_icons(cx);
            }
            return;
        }

        if sig != self.last_allowed_sig {
            self.last_allowed_sig = sig;
            if self.selected_category.is_some() {
                self.reset_and_fetch(cx);
            } else {
                self.queue_visible_icons(cx);
                cx.notify();
            }
        }
    }

    /// 计算当前分类在当前平台筛选下的精确总数（与大厅「N 款可用」与后端 `res.total` 同源）。
    pub fn current_category_count(&self, cx: &App) -> usize {
        let Some(cat) = &self.selected_category else {
            return 0;
        };
        let filtered = self.app_store.read(cx).catalog_platform_filtered_apps();
        filtered.iter().filter(|a| match_category(a, cat)).count()
    }
}

impl Render for CategoriesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let initial_cols = featured_grid_columns(
            f32::from(window.viewport_size().width),
            FeaturedGridVariant::Standard,
        );
        let cols_state = window.use_keyed_state("categories-bento-cols", cx, |_, _| initial_cols);
        let cols = *cols_state.read(cx);
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let (platform_empty, filtered_apps) = {
            let s = self.app_store.read(cx);
            (
                s.platform_filter.is_empty(),
                s.catalog_platform_filtered_apps(),
            )
        };
        let (stats, max_count, total_count) = compute_category_stats(&filtered_apps);
        let selected_cat = self.selected_category.clone();
        let current_meta = selected_cat.as_deref().and_then(|cid| {
            CATEGORY_DEFINITIONS
                .iter()
                .find(|m| m.id.eq_ignore_ascii_case(cid))
                .copied()
        });
        let selected_count = selected_cat
            .as_deref()
            .and_then(|cid| stats.iter().find(|e| e.meta.id == cid).map(|e| e.count))
            .unwrap_or(0);
        let cols_for_probe = cols_state.clone();
        let width_probe = canvas(
            move |bounds, _, cx| {
                let w = f32::from(bounds.size.width);
                let next_cols = featured_grid_columns(w, FeaturedGridVariant::Standard);
                if *cols_for_probe.read(cx) != next_cols {
                    let st = cols_for_probe.clone();
                    cx.defer(move |cx| {
                        st.update(cx, |c, cx| {
                            if *c != next_cols {
                                *c = next_cols;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .w_full()
        .h(px(0.0));

        let view_back = cx.entity().downgrade();
        let view_reset = cx.entity().downgrade();
        let view_retry = cx.entity().downgrade();
        let view_more = cx.entity().downgrade();
        let store_reset_hall = self.app_store.clone();
        let store_reset_sub = self.app_store.clone();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(current_meta.map(|m| m.icon).unwrap_or(YeziIcon::Tag))
                            .size(px(17.0))
                            .text_color(if current_meta.is_some() {
                                palette.brand_primary
                            } else {
                                palette.text_primary
                            }),
                    )
                    .child(
                        div()
                            .text_color(palette.text_primary)
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .child(
                                current_meta
                                    .map(|m| t(locale, m.name_key).to_string())
                                    .unwrap_or_else(|| t(locale, "categories.title").to_string()),
                            ),
                    )
                    .child(CountBadge::new(if selected_cat.is_some() {
                        selected_count
                    } else {
                        total_count
                    })),
            )
            .when(selected_cat.is_some(), |this| {
                this.child(
                    Button::new("categories-back-to-hall")
                        .secondary()
                        .small()
                        .compact()
                        .icon(Icon::new(YeziIcon::ArrowLeft).size(px(13.0)))
                        .label(t(locale, "categories.back_to_hall").to_string())
                        .on_click(move |_, _, cx| {
                            let _ = view_back.update(cx, |this, cx| {
                                this.select_category(None, cx);
                            });
                        }),
                )
            });

        if selected_cat.is_none() {
            // 分类大厅态：12 栅格 Bento（4 列时 2+4+4，余数行置顶加宽，无空槽）
            let stats_len = stats.len();
            let card_elements: Vec<AnyElement> = stats
                .into_iter()
                .map(|stat| {
                    let cat_id = stat.meta.id;
                    let view_pick = cx.entity().downgrade();
                    let count_text: SharedString = if stat.count > 0 {
                        t_args(
                            locale,
                            "categories.apps_available",
                            &[("count", &stat.count.to_string())],
                        )
                        .into()
                    } else {
                        t(locale, "categories.no_apps_for_platform").into()
                    };
                    let share_pct = if max_count > 0 && stat.count > 0 {
                        (stat.count as f32 / max_count as f32).clamp(0.14, 1.0)
                    } else {
                        0.0
                    };
                    let preview_names: SharedString = stat
                        .preview_apps
                        .iter()
                        .map(|a| a.core.name.clone())
                        .collect::<Vec<_>>()
                        .join(" · ")
                        .into();

                    v_flex()
                        .id(SharedString::from(format!("category-card-{cat_id}")))
                        .w_full()
                        .min_w_0()
                        .p(px(14.0))
                        .gap(px(10.0))
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(palette.border_default)
                        .bg(palette.bg_card)
                        .when(stat.count == 0, |this| this.opacity(0.6))
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(palette.bg_hover)
                                .border_color(palette.border_highlight)
                        })
                        .on_click(move |_, _, cx| {
                            let _ = view_pick.update(cx, |this, cx| {
                                this.select_category(Some(cat_id.to_string()), cx);
                            });
                        })
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .size(px(34.0))
                                                .rounded(theme.radii.md)
                                                .border_1()
                                                .border_color(palette.border_subtle)
                                                .bg(palette.bg_fill_control)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .child(
                                                    Icon::new(stat.meta.icon)
                                                        .size(px(17.0))
                                                        .text_color(palette.text_primary),
                                                ),
                                        )
                                        .child(
                                            v_flex()
                                                .min_w_0()
                                                .gap(px(1.0))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_color(palette.text_primary)
                                                        .text_size(theme.typography.base)
                                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                        .child(
                                                            t(locale, stat.meta.name_key)
                                                                .to_string(),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(palette.text_tertiary)
                                                        .text_size(theme.typography.xs)
                                                        .child(format!("/{cat_id}")),
                                                ),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .flex_shrink_0()
                                        .child(
                                            div()
                                                .text_color(palette.text_secondary)
                                                .text_size(theme.typography.xs)
                                                .font_weight(FONT_WEIGHT_MEDIUM)
                                                .child(count_text),
                                        )
                                        .child(
                                            Icon::new(YeziIcon::ArrowUpRight)
                                                .size(px(13.0))
                                                .text_color(palette.text_tertiary),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_color(palette.text_secondary)
                                .text_size(theme.typography.sm)
                                .line_height(relative(1.4))
                                .truncate()
                                .child(t(locale, stat.meta.desc_key).to_string()),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .pt(px(2.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .flex_1()
                                        .min_w_0()
                                        .when(!stat.preview_apps.is_empty(), |this| {
                                            this.child(
                                                h_flex().items_center().gap(px(4.0)).children(
                                                    stat.preview_apps.into_iter().map(|app| {
                                                        let mut frame = AppIconFrame::new(
                                                            app.core.name.clone(),
                                                        )
                                                        .app_id(app.core.id.clone())
                                                        .size(AppIconFrameSize::Sm);
                                                        let icon_str = app.core.icon.trim();
                                                        if !icon_str.is_empty() {
                                                            if icon_str.starts_with("http://")
                                                                || icon_str.starts_with("https://")
                                                            {
                                                                frame = frame.remote_url_hint(
                                                                    icon_str.to_string(),
                                                                );
                                                            } else {
                                                                frame = frame.local_path(Some(
                                                                    PathBuf::from(icon_str),
                                                                ));
                                                            }
                                                        }
                                                        frame
                                                    }),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(palette.text_tertiary)
                                                    .text_size(theme.typography.xs)
                                                    .child(preview_names),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .w(px(56.0))
                                        .h(px(4.0))
                                        .rounded(theme.radii.pill)
                                        .bg(palette.bg_fill_control)
                                        .overflow_hidden()
                                        .when(share_pct > 0.0, |this| {
                                            this.child(
                                                div()
                                                    .h_full()
                                                    .w(relative(share_pct))
                                                    .rounded(theme.radii.pill)
                                                    .bg(palette.brand_primary),
                                            )
                                        }),
                                ),
                        )
                        .into_any_element()
                })
                .collect();

            let mut cards_iter = card_elements.into_iter();
            let rows: Vec<Vec<AnyElement>> = bento_row_sizes(stats_len, cols)
                .into_iter()
                .map(|n| cards_iter.by_ref().take(n).collect())
                .collect();

            return v_flex()
                .id("categories-hall-view")
                .w_full()
                .gap(px(14.0))
                .child(width_probe)
                .child(header)
                .when(platform_empty || filtered_apps.is_empty(), |this| {
                    this.child(
                        FilterEmptyState::new(
                            "categories-hall-filter-reset",
                            t(locale, "categories.no_apps_device_filter").to_string(),
                            t(locale, "categories.reset_device_filter").to_string(),
                            move |_, _, cx| {
                                store_reset_hall.update(cx, |s, cx| s.reset_platform_filter(cx));
                            },
                        )
                        .icon(YeziIcon::Tag)
                        .description(
                            t(locale, "categories.no_apps_device_filter_desc").to_string(),
                        ),
                    )
                })
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(10.0))
                        .children(rows.into_iter().map(|row| {
                            h_flex().w_full().gap(px(10.0)).children(
                                row.into_iter().map(|el| div().flex_1().min_w_0().child(el)),
                            )
                        })),
                )
                .into_any_element();
        }

        // 单分类详情态
        let by_id = build_apps_by_id(&filtered_apps);
        let visible_apps: Vec<AppSummary> = self
            .paged_ids
            .iter()
            .filter_map(|id| by_id.get(id).cloned())
            .collect();
        let settled = !self.loading && !self.error;
        let show_empty = platform_empty || (settled && !self.has_more && visible_apps.is_empty());
        let visible_rc = Rc::new(visible_apps);
        let row_count = visible_rc.len();

        v_flex()
            .id("categories-detail-view")
            .w_full()
            .gap(px(14.0))
            .child(header)
            .when(show_empty, |this| {
                this.child(
                    FilterEmptyState::new(
                        "categories-sub-filter-reset",
                        t(locale, "categories.category_empty_for_platform").to_string(),
                        t(locale, "categories.reset_device_filter").to_string(),
                        move |_, _, cx| {
                            store_reset_sub.update(cx, |s, cx| s.reset_platform_filter(cx));
                            let _ = view_reset.update(cx, |this, cx| {
                                this.select_category(None, cx);
                            });
                        },
                    )
                    .icon(YeziIcon::Tag),
                )
            })
            .when(!show_empty && row_count > 0, |this| {
                let apps_clone = Rc::clone(&visible_rc);
                let store_clone = self.app_store.clone();
                this.child(
                    AppRowList::new("categories-app-row-list", row_count, move |ix, _, cx| {
                        let app = apps_clone[ix].clone();
                        AppCard::new(
                            SharedString::from(format!("cat-row-{ix}-{}", app.core.id)),
                            app,
                        )
                        .bind_app_store(store_clone.clone(), cx)
                    })
                    .sizing_behavior(ListSizingBehavior::Infer),
                )
            })
            .when(self.loading, |this| {
                this.child(
                    div()
                        .w_full()
                        .py(px(14.0))
                        .flex()
                        .justify_center()
                        .text_color(palette.text_secondary)
                        .text_size(theme.typography.sm)
                        .child(t(locale, "categories.list_loading").to_string()),
                )
            })
            .when(self.error && !self.loading, |this| {
                this.child(
                    StatusBanner::new(
                        NoticeTone::Error,
                        t(locale, "categories.list_error").to_string(),
                    )
                    .icon(YeziIcon::AlertTriangle)
                    .action(
                        Button::new("categories-retry-btn")
                            .secondary()
                            .xsmall()
                            .compact()
                            .label(t(locale, "categories.retry").to_string())
                            .on_click(move |_, _, cx| {
                                let _ = view_retry.update(cx, |this, cx| this.retry(cx));
                            }),
                    ),
                )
            })
            .when(!show_empty && self.has_more && settled, |this| {
                this.child(
                    div().w_full().py(px(8.0)).flex().justify_center().child(
                        Button::new("categories-load-more")
                            .secondary()
                            .small()
                            .label(t(locale, "categories.load_more").to_string())
                            .on_click(move |_, _, cx| {
                                let _ = view_more.update(cx, |this, cx| this.load_more(cx));
                            }),
                    ),
                )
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
    use yezi_core::github::models::CatalogItem;
    use yezi_core::runtime::BootstrapOptions;

    #[test]
    fn bento_rows_fill_twelve_column_grid_without_empty_slots() {
        assert_eq!(bento_row_sizes(10, 4), vec![2, 4, 4]);
        assert_eq!(bento_row_sizes(10, 2), vec![2, 2, 2, 2, 2]);
        assert_eq!(bento_row_sizes(10, 1), vec![1; 10]);
        assert_eq!(bento_row_sizes(8, 4), vec![4, 4]);
        assert!(bento_row_sizes(0, 4).is_empty());
    }

    #[gpui::test]
    fn categories_view_hall_count_matches_detail_badge_and_restores_sidebar_on_back(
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

        // 25 dev apps (> 20 per page) + 3 media apps
        let mut items: Vec<CatalogItem> = (0..25)
            .map(|i| CatalogItem {
                id: format!("acme/dev-{i}"),
                name: format!("Dev {i}"),
                owner: "acme".to_string(),
                repo: format!("dev-{i}"),
                icon: String::new(),
                icon_bg: String::new(),
                description: format!("Dev tool {i}"),
                description_en: Some(format!("Dev tool {i}")),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                aliases: vec![],
                alternatives: vec![],
                default_version: "1.0.0".to_string(),
                added_at: None,
                license: "MIT".to_string(),
                stars: 100 + i as u64,
                forks: 1,
                is_verified: true,
                homepage: None,
                install_dirs: vec![],
                search_subdirs: vec![],
                publishers: vec![],
                platforms: vec!["windows".to_string()],
                identifiers: Default::default(),
            })
            .collect();
        for i in 0..3 {
            items.push(CatalogItem {
                id: format!("acme/media-{i}"),
                name: format!("Media {i}"),
                owner: "acme".to_string(),
                repo: format!("media-{i}"),
                icon: String::new(),
                icon_bg: String::new(),
                description: format!("Media app {i}"),
                description_en: None,
                category: "media".to_string(),
                category_name: "影音视听".to_string(),
                aliases: vec![],
                alternatives: vec![],
                default_version: "1.0.0".to_string(),
                added_at: None,
                license: "MIT".to_string(),
                stars: 50,
                forks: 1,
                is_verified: true,
                homepage: None,
                install_dirs: vec![],
                search_subdirs: vec![],
                publishers: vec![],
                platforms: vec!["macos".to_string()],
                identifiers: Default::default(),
            });
        }
        core.state.catalog.set_collected_items(items);

        let (store, view, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.catalog
                    .set_full_catalog_apps(core.state.catalog.merged_summaries());
                s.navigate(ViewType::Categories, cx);
            });

            let mut slot = None;
            let st_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let v = cx.new(|cx| CategoriesView::new(st_win, window, cx));
                    slot = Some(v.clone());
                    cx.new(|cx| Root::new(v, window, cx))
                })
                .unwrap();
            (store, slot.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1000.0), px(720.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // Hall state reports None -> full catalog counts
        let all_summaries = core.state.catalog.merged_summaries();
        let expected_all = select_platform_counts(&all_summaries, &HashSet::new());
        let dev_summaries: Vec<AppSummary> = all_summaries
            .iter()
            .filter(|a| a.core.category == "dev")
            .cloned()
            .collect();
        assert!(dev_summaries.len() >= 25);
        let expected_dev = select_platform_counts(&dev_summaries, &HashSet::new());

        cx.read(|cx| {
            assert!(store
                .read(cx)
                .platform_filter
                .view_platform_counts
                .is_none());
            let sb = store.read(cx).sidebar_platform_counts();
            assert_eq!(sb.windows, expected_all.windows);
            assert_eq!(sb.macos, expected_all.macos);
        });

        // Click into "dev" category -> first frame CountBadge is total backend dev count (NOT page size 20)
        view.update(&mut vcx, |v, cx| {
            v.select_category(Some("dev".to_string()), cx);
        });
        cx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            assert_eq!(
                view.read(cx).current_category_count(cx),
                dev_summaries.len()
            );
            let sb = store.read(cx).sidebar_platform_counts();
            assert_eq!(sb.windows, expected_dev.windows);
            assert_eq!(sb.macos, expected_dev.macos);
        });

        // Back to hall -> sidebar restores full catalog counts (None slot)
        view.update(&mut vcx, |v, cx| {
            v.select_category(None, cx);
        });
        cx.read(|cx| {
            assert!(store
                .read(cx)
                .platform_filter
                .view_platform_counts
                .is_none());
            let sb = store.read(cx).sidebar_platform_counts();
            assert_eq!(sb.windows, expected_all.windows);
            assert_eq!(sb.macos, expected_all.macos);
        });

        // Same-category re-entry re-reports counts even when the slot was cleared meanwhile
        view.update(&mut vcx, |v, cx| {
            v.select_category(Some("dev".to_string()), cx);
        });
        cx.run_until_parked();
        store.update(&mut vcx, |s, cx| {
            s.report_view_platform_counts(ViewType::Categories, None, cx);
        });
        view.update(&mut vcx, |v, cx| {
            v.last_reported_counts = None;
            v.select_category(Some("dev".to_string()), cx);
        });
        cx.read(|cx| {
            let sb = store.read(cx).sidebar_platform_counts();
            assert_eq!(sb.windows, expected_dev.windows);
        });

        // Leaving the route drops back to the hall
        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Latest, cx));
        cx.run_until_parked();
        cx.read(|cx| assert!(view.read(cx).selected_category().is_none()));
    }
}
