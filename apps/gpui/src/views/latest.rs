//! 最新视图（`LatestView`）：7d / 30d / 90d 收录时间窗与「最近更新」、后端 `allowed_ids` 预过滤分页、
//! `matched_ids` 侧栏平台分布上报、精确 `CountBadge` 与空态分流。

use crate::app_runtime::{spawn_core, TaskSlot, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppCard, AppRowList, CountBadge, FilterEmptyState, SegmentedControl, SegmentedOption,
};
use crate::i18n::{t_args, t_static, Locale};
use crate::stores::selectors::count_platform_rows;
use crate::stores::{AppEvent, AppStore, PlatformCounts, ViewType};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::{RouteCandidates, RouteChange, ViewRoute};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, Context, Entity, InteractiveElement as _,
    IntoElement, ListSizingBehavior, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;
use yezi_core::services::LatestWindow;

pub const LATEST_APPS_PER_PAGE: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LatestTimeWindow {
    Days7,
    #[default]
    Days30,
    Days90,
    Released,
}

impl LatestTimeWindow {
    pub const fn to_core(self) -> LatestWindow {
        match self {
            Self::Days7 => LatestWindow::Days7,
            Self::Days30 => LatestWindow::Days30,
            Self::Days90 => LatestWindow::Range {
                min_days: Some(30),
                max_days: Some(90),
            },
            Self::Released => LatestWindow::RecentReleases,
        }
    }

    /// 90 天是收录窗口的上限，最近更新没有更宽的档位：两者的空态都引导去分类浏览。
    const fn is_widest(self) -> bool {
        matches!(self, Self::Days90 | Self::Released)
    }
}

/// 发版时间文案（今天 / N 天前更新）；日期缺失或无法解析时为 `None`。
fn released_text(
    released_at: Option<&str>,
    today_days: i64,
    locale: Locale,
) -> Option<SharedString> {
    let released = yezi_core::date_utils::parse_ymd_to_days(released_at?)?;
    Some(match (today_days - released).max(0) {
        0 => t_static(locale, "latest.released_today"),
        days => t_args(
            locale,
            "latest.released_days_ago",
            &[("count", &days.to_string())],
        )
        .into(),
    })
}

/// 根据 `matched_ids` 对照全量合并目录零网络计算当前时间窗全平台分布。
pub fn compute_window_platform_counts(
    matched_ids: &[String],
    full_merged: &[AppSummary],
    resolved_other_ids: &HashSet<String>,
) -> PlatformCounts {
    let matched_set: HashSet<String> = matched_ids
        .iter()
        .map(|id| canonical_lookup_id(id))
        .filter(|id| !id.is_empty())
        .collect();
    let rows = full_merged
        .iter()
        .filter(|a| matched_set.contains(&canonical_lookup_id(&a.core.id)));
    count_platform_rows(
        rows.map(|row| (row.core.id.as_str(), row.core.platforms.as_slice())),
        resolved_other_ids,
    )
}

pub struct LatestView {
    page_read: TaskSlot,
    app_store: Entity<AppStore>,
    active_window: LatestTimeWindow,
    fetched_apps: Rc<Vec<Rc<AppSummary>>>,
    total_count: Option<usize>,
    has_more: bool,
    loading: bool,
    error: bool,
    matched_ids: Option<Vec<String>>,
    next_page: u32,
    gen_seq: u64,
    candidates: RouteCandidates,
    last_reported_counts: Option<PlatformCounts>,
    _subscriptions: Vec<Subscription>,
}

impl LatestView {
    pub fn new(app_store: Entity<AppStore>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub_store = cx.observe(&app_store, |this, _, cx| {
            crate::frame_trace::count("observe.latest");
            this.sync_route(cx);
        });
        let sub_ev = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| match event {
            AppEvent::ViewNearBottom { view } if *view == ViewType::Latest => {
                this.on_near_bottom(cx);
            }
            _ => {}
        });

        let mut view = Self {
            page_read: TaskSlot::default(),
            app_store,
            active_window: LatestTimeWindow::Days30,
            fetched_apps: Rc::new(Vec::new()),
            total_count: None,
            has_more: false,
            loading: false,
            error: false,
            matched_ids: None,
            next_page: 2,
            gen_seq: 0,
            candidates: RouteCandidates::default(),
            last_reported_counts: None,
            _subscriptions: vec![sub_store, sub_ev],
        };

        view.sync_route(cx);
        view
    }

    #[cfg(test)]
    pub(crate) fn seed_rows(&mut self, rows: Vec<AppSummary>) {
        self.total_count = Some(rows.len());
        self.fetched_apps = Rc::new(rows.into_iter().map(Rc::new).collect());
        self.loading = false;
        self.error = false;
    }

    pub fn active_window(&self) -> LatestTimeWindow {
        self.active_window
    }

    pub fn total_count(&self) -> Option<usize> {
        self.total_count
    }

    pub fn set_window(&mut self, window: LatestTimeWindow, cx: &mut Context<Self>) {
        if self.active_window == window {
            return;
        }
        self.active_window = window;
        self.reset_and_fetch(cx);
    }

    pub fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading || !self.has_more {
            return;
        }
        let page = self.next_page.max(2);
        self.request_page(self.active_window, page, self.gen_seq, cx);
    }

    pub fn retry(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let page = if self.fetched_apps.is_empty() {
            1
        } else {
            self.next_page.max(2)
        };
        self.request_page(self.active_window, page, self.gen_seq, cx);
    }

    pub fn on_near_bottom(&mut self, cx: &mut Context<Self>) {
        if !self.loading && !self.error && self.has_more {
            self.load_more(cx);
        }
    }

    fn reset_and_fetch(&mut self, cx: &mut Context<Self>) {
        self.gen_seq = self.gen_seq.wrapping_add(1);
        let gen = self.gen_seq;
        self.fetched_apps = Rc::new(Vec::new());
        self.total_count = None;
        self.matched_ids = None;
        self.next_page = 2;
        self.has_more = false;
        self.error = false;
        self.last_reported_counts = None;
        self.request_page(self.active_window, 1, gen, cx);
    }

    fn request_page(&mut self, win: LatestTimeWindow, page: u32, gen: u64, cx: &mut Context<Self>) {
        if ViewRoute::from_store(self.app_store.read(cx)) != ViewRoute::Latest {
            return;
        }
        crate::frame_trace::count("request.latest");
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            self.loading = false;
            cx.notify();
            return;
        };
        let allowed_ids = self
            .app_store
            .read(cx)
            .allowed_catalog_ids()
            .as_ref()
            .clone();
        self.loading = true;
        self.error = false;
        cx.notify();

        let core_win = win.to_core();
        let ranked_ids = self.matched_ids.clone();
        let task = spawn_core(
            cx,
            async move {
                core.catalog().get_latest_catalog_apps(
                    core_win,
                    Some(page),
                    Some(LATEST_APPS_PER_PAGE),
                    Some(allowed_ids),
                    ranked_ids,
                )
            },
            move |this, res, cx| this.finish_page(page, gen, res, cx),
        );
        self.page_read.replace(task);
    }

    fn finish_page(
        &mut self,
        page: u32,
        gen: u64,
        res: yezi_core::AppResult<yezi_core::services::FeedPage>,
        cx: &mut Context<Self>,
    ) {
        if self.gen_seq != gen
            || ViewRoute::from_store(self.app_store.read(cx)) != ViewRoute::Latest
        {
            return;
        }
        self.loading = false;
        match res {
            Ok(feed) => {
                if page == 1 {
                    self.fetched_apps = Rc::new(feed.items.into_iter().map(Rc::new).collect());
                } else {
                    let mut seen: HashSet<String> = self
                        .fetched_apps
                        .iter()
                        .map(|a| canonical_lookup_id(&a.core.id))
                        .collect();
                    for item in feed.items {
                        let k = canonical_lookup_id(&item.core.id);
                        if seen.insert(k) {
                            Rc::make_mut(&mut self.fetched_apps).push(Rc::new(item));
                        }
                    }
                }
                self.total_count = Some(feed.total);
                if let Some(m) = feed.matched_ids {
                    self.matched_ids = Some(m);
                }
                if page >= self.next_page {
                    self.next_page = page + 1;
                }
                self.has_more = feed.has_more;
                self.error = false;
                self.sync_sidebar_counts(cx);
                self.queue_visible_icons(cx);
            }
            Err(_) => {
                self.error = true;
            }
        }
        cx.notify();
    }

    fn sync_sidebar_counts(&mut self, cx: &mut Context<Self>) {
        let Some(matched) = self.matched_ids.as_deref() else {
            return;
        };
        let counts = {
            let s = self.app_store.read(cx);
            compute_window_platform_counts(
                matched,
                &s.catalog.full_merged_catalog_apps,
                &s.platform_filter.resolved_other_ids,
            )
        };
        if self.last_reported_counts != Some(counts) {
            self.last_reported_counts = Some(counts);
            self.app_store.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Latest, Some(counts), cx);
            });
        }
    }

    fn queue_visible_icons(&self, cx: &mut App) {
        crate::frame_trace::count("preheat.latest");
        let Some(icon_store) = self.app_store.read(cx).icon_store() else {
            return;
        };
        let rows: Vec<(String, String)> = self
            .fetched_apps
            .iter()
            .filter(|a| !a.core.icon.trim().is_empty())
            .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
            .collect();
        if rows.is_empty() {
            return;
        }
        icon_store.update(cx, |ic, cx| ic.queue_row_icons(&rows, cx));
    }

    fn sync_route(&mut self, cx: &mut Context<Self>) {
        match self
            .candidates
            .sync(ViewRoute::Latest, self.app_store.read(cx))
        {
            RouteChange::Entered | RouteChange::Changed => self.reset_and_fetch(cx),
            RouteChange::CountsChanged => self.sync_sidebar_counts(cx),
            RouteChange::Left => {
                self.last_reported_counts = None;
                self.page_read.cancel();
                self.gen_seq = self.gen_seq.wrapping_add(1);
                self.loading = false;
            }
            RouteChange::Inactive | RouteChange::Unchanged => {}
        }
    }
}

impl Render for LatestView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let (platform_empty, visible_rows) = {
            let s = self.app_store.read(cx);
            let rows: Vec<_> = self
                .fetched_apps
                .iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    let key = canonical_lookup_id(&row.core.id);
                    let use_live = self.candidates.lookup(s, &key).is_some();
                    (use_live || self.matched_ids.is_some()).then_some((key, index, use_live))
                })
                .collect();
            (s.platform_filter.is_empty(), rows)
        };

        let settled = !self.loading && !self.error;
        let window_empty = settled && self.matched_ids.as_ref().is_some_and(|ids| ids.is_empty());
        let filter_empty =
            !window_empty && (platform_empty || (settled && visible_rows.is_empty()));

        let show_count_badge = settled && self.total_count.is_some();
        let badge_val = self.total_count.unwrap_or(0);

        let window_options = vec![
            SegmentedOption::new(
                LatestTimeWindow::Days7,
                t_static(locale, "latest.filter_7d"),
            ),
            SegmentedOption::new(
                LatestTimeWindow::Days30,
                t_static(locale, "latest.filter_30d"),
            ),
            SegmentedOption::new(
                LatestTimeWindow::Days90,
                t_static(locale, "latest.filter_90d"),
            ),
            SegmentedOption::new(
                LatestTimeWindow::Released,
                t_static(locale, "latest.filter_released"),
            ),
        ];
        let active_window = self.active_window;
        let is_released = active_window == LatestTimeWindow::Released;

        let view_win = cx.entity().downgrade();
        let store_reset = self.app_store.clone();
        let store_cat = self.app_store.clone();
        let view_30 = cx.entity().downgrade();
        let view_90 = cx.entity().downgrade();
        let view_retry = cx.entity().downgrade();
        let view_more = cx.entity().downgrade();

        let visible_rc = Rc::new(visible_rows);
        let row_count = visible_rc.len();

        v_flex()
            .id("latest-view")
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .mt(px(16.0))
                    .mb(px(16.0))
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Icon::new(YeziIcon::Clock)
                                    .size(px(18.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child(t_static(locale, "latest.title")),
                            )
                            .when(show_count_badge, |this| {
                                this.child(CountBadge::new(badge_val))
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .mb(px(16.0))
                    .items_center()
                    .child(SegmentedControl::new(
                        "latest-window-segmented",
                        self.active_window,
                        window_options,
                        move |next, _, cx| {
                            let val = *next;
                            let _ = view_win.update(cx, |this, cx| {
                                this.set_window(val, cx);
                            });
                        },
                    )),
            )
            .when(filter_empty, |this| {
                this.child(
                    FilterEmptyState::new(
                        "latest-filter-reset",
                        t_static(locale, "categories.no_apps_device_filter"),
                        t_static(locale, "categories.reset_device_filter"),
                        move |_, _, cx| {
                            store_reset.update(cx, |s, cx| s.reset_platform_filter(cx));
                        },
                    )
                    .description(t_static(locale, "categories.no_apps_device_filter_desc")),
                )
            })
            .when(window_empty, |this| {
                let (title, desc) = match active_window {
                    LatestTimeWindow::Released => {
                        ("latest.empty_title_released", "latest.empty_desc_released")
                    }
                    LatestTimeWindow::Days90 => ("latest.empty_title", "latest.empty_desc_90d"),
                    _ => ("latest.empty_title", "latest.empty_desc"),
                };
                let (title, desc) = (t_static(locale, title), t_static(locale, desc));
                this.child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .justify_center()
                        .text_center()
                        .px(px(24.0))
                        .py(px(36.0))
                        .gap(px(12.0))
                        .bg(palette.bg_card)
                        .border_1()
                        .border_color(palette.border_default)
                        .rounded(theme.radii.md)
                        .child(
                            div().mb(px(4.0)).child(
                                Icon::new(YeziIcon::Calendar)
                                    .size(px(32.0))
                                    .text_color(palette.text_tertiary),
                            ),
                        )
                        .child(
                            div()
                                .text_size(px(15.0
                                    * theme.ui_scale.factor()
                                    * theme.font_scale.factor()))
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(title),
                        )
                        .child(
                            div()
                                .max_w(px(420.0))
                                .text_size(theme.typography.base)
                                .text_color(palette.text_secondary)
                                .child(desc),
                        )
                        .child(
                            h_flex()
                                .mt(px(8.0))
                                .items_center()
                                .gap(px(8.0))
                                .when(self.active_window == LatestTimeWindow::Days7, |b| {
                                    let v30 = view_30.clone();
                                    b.child(
                                        Button::new("latest-switch-30d")
                                            .secondary()
                                            .h(theme.space(28.0))
                                            .px(px(8.0))
                                            .text_size(theme.typography.sm)
                                            .label(t_static(locale, "latest.switch_to_30d"))
                                            .on_click(move |_, _, cx| {
                                                let _ = v30.update(cx, |this, cx| {
                                                    this.set_window(LatestTimeWindow::Days30, cx);
                                                });
                                            }),
                                    )
                                })
                                .when(!active_window.is_widest(), |b| {
                                    let v90 = view_90.clone();
                                    b.child(
                                        Button::new("latest-switch-90d")
                                            .primary()
                                            .h(theme.space(28.0))
                                            .px(px(8.0))
                                            .text_size(theme.typography.sm)
                                            .label(t_static(locale, "latest.switch_to_90d"))
                                            .on_click(move |_, _, cx| {
                                                let _ = v90.update(cx, |this, cx| {
                                                    this.set_window(LatestTimeWindow::Days90, cx);
                                                });
                                            }),
                                    )
                                })
                                .when(active_window.is_widest(), |b| {
                                    b.child(
                                        Button::new("latest-explore-categories")
                                            .secondary()
                                            .h(theme.space(28.0))
                                            .px(px(8.0))
                                            .text_size(theme.typography.sm)
                                            .label(t_static(locale, "latest.explore_categories"))
                                            .on_click(move |_, _, cx| {
                                                store_cat.update(cx, |s, cx| {
                                                    s.navigate(ViewType::Categories, cx);
                                                });
                                            }),
                                    )
                                }),
                        ),
                )
            })
            .when(!filter_empty && !window_empty && row_count > 0, |this| {
                let apps_clone = Rc::clone(&visible_rc);
                let store_clone = self.app_store.clone();
                let keys = visible_rc.clone();
                let fetched = self.fetched_apps.clone();
                let today_days = yezi_core::date_utils::today_days();
                this.child(
                    AppRowList::new("latest-app-row-list", row_count, move |ix, _, cx| {
                        let (key, index, use_live) = &apps_clone[ix];
                        let app = use_live
                            .then(|| store_clone.read(cx).catalog.merged_by_key(key))
                            .flatten()
                            .unwrap_or_else(|| fetched[*index].as_ref())
                            .clone();
                        let released = is_released
                            .then(|| {
                                released_text(app.core.released_at.as_deref(), today_days, locale)
                            })
                            .flatten();
                        AppCard::new(
                            SharedString::from(format!("latest-row-{ix}-{}", app.core.id)),
                            app,
                        )
                        .released_text(released)
                        .bind_app_store(store_clone.clone(), cx)
                    })
                    .row_key(move |ix| keys[ix].0.clone())
                    .sizing_behavior(ListSizingBehavior::Infer),
                )
            })
            .when(self.loading, |this| {
                this.child(
                    div()
                        .w_full()
                        .py(px(16.0))
                        .flex()
                        .justify_center()
                        .text_color(palette.text_secondary)
                        .text_size(theme.typography.base)
                        .child(t_static(locale, "latest.list_loading")),
                )
            })
            .when(self.error && !self.loading, |this| {
                this.child(
                    h_flex()
                        .w_full()
                        .py(px(16.0))
                        .gap(px(8.0))
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.base)
                                .child(t_static(locale, "latest.list_error")),
                        )
                        .child(
                            Button::new("latest-retry-btn")
                                .secondary()
                                .h(theme.space(28.0))
                                .px(px(8.0))
                                .text_size(theme.typography.sm)
                                .label(t_static(locale, "latest.retry"))
                                .on_click(move |_, _, cx| {
                                    let _ = view_retry.update(cx, |this, cx| this.retry(cx));
                                }),
                        ),
                )
            })
            .when(
                !filter_empty && !window_empty && self.has_more && settled,
                |this| {
                    this.child(
                        div()
                            .w_full()
                            .pt(px(8.0))
                            .pb(px(24.0))
                            .flex()
                            .justify_center()
                            .child(
                                Button::new("latest-load-more")
                                    .secondary()
                                    .h(theme.space(30.0))
                                    .px(px(12.0))
                                    .text_size(theme.typography.base)
                                    .label(t_static(locale, "latest.load_more"))
                                    .on_click(move |_, _, cx| {
                                        let _ = view_more.update(cx, |this, cx| this.load_more(cx));
                                    }),
                            ),
                    )
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{size, AppContext as _, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::collections::BTreeSet;
    use yezi_core::github::models::CatalogItem;
    use yezi_core::models::AppCore;
    use yezi_core::runtime::BootstrapOptions;

    fn sample_summary(id: &str, platforms: Vec<&str>, added_at: Option<&str>) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: id.to_string(),
                description_en: Some(format!("Desc {id}")),
                owner: "acme".to_string(),
                repo: id.split('/').nth(1).unwrap_or("app").to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: format!("简介 {id}"),
                stars: 100,
                forks: 5,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: true,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: platforms.into_iter().map(str::to_string).collect(),
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: added_at.map(str::to_string),
                released_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[test]
    fn released_text_counts_utc_days_and_skips_missing_dates() {
        let today = yezi_core::date_utils::parse_ymd_to_days("2026-12-22").unwrap();
        let text = |date| released_text(date, today, Locale::ZhCn).map(|s| s.to_string());
        assert_eq!(text(Some("2026-12-22")).as_deref(), Some("今天更新"));
        assert_eq!(text(Some("2026-12-23")).as_deref(), Some("今天更新"));
        assert_eq!(text(Some("2026-12-19")).as_deref(), Some("3 天前更新"));
        assert_eq!(text(Some("bad")), None);
        assert_eq!(text(None), None);
    }

    #[test]
    fn allowed_ids_passes_empty_vec_when_no_platform_selected() {
        let mut cx_dummy_items = vec![
            sample_summary("acme/win", vec!["windows"], Some("2026-12-06")),
            sample_summary("acme/mac", vec!["macos"], Some("2026-12-06")),
        ];
        let matched = vec!["acme/win".to_string(), "acme/mac".to_string()];
        let counts = compute_window_platform_counts(&matched, &cx_dummy_items, &HashSet::new());
        assert_eq!(counts.windows, 1);
        assert_eq!(counts.macos, 1);
        assert_eq!(counts.linux, 0);
        cx_dummy_items.clear();
    }

    #[gpui::test]
    fn allowed_ids_follow_platform_changes_and_same_length_replacements(cx: &mut TestAppContext) {
        use crate::stores::PlatformId;
        let store = cx.update(AppStore::init);
        store.update(cx, |s, cx| {
            s.catalog.set_full_catalog_apps(vec![
                sample_summary("acme/z", vec![], None),
                sample_summary("Acme/A", vec!["windows"], None),
                sample_summary("acme/a", vec!["windows"], None),
            ]);
            s.set_selected_platforms(BTreeSet::from([PlatformId::Windows]), cx);
            assert_eq!(s.allowed_catalog_ids().as_slice(), ["acme/a", "acme/z"]);
            s.confirm_platform_other_ids(&["acme/z".into()], cx);
            assert_eq!(s.allowed_catalog_ids().as_slice(), ["acme/a"]);
            s.apply_detail_write_through(
                &yezi_core::models::AppDetail {
                    core: sample_summary("acme/a", vec!["linux"], None).core,
                    changelog: String::new(),
                    readme_markdown: String::new(),
                    readme_variants: None,
                    releases: vec![],
                    cached_at: None,
                    is_stale: None,
                    is_private: false,
                },
                cx,
            );
            assert!(s.allowed_catalog_ids().is_empty());
            s.catalog.set_full_catalog_apps(vec![
                sample_summary("acme/b", vec!["linux"], None),
                sample_summary("acme/c", vec!["windows"], None),
                sample_summary("acme/z", vec![], None),
            ]);
            assert_eq!(s.allowed_catalog_ids().as_slice(), ["acme/c"]);
            s.set_selected_platforms(BTreeSet::from([PlatformId::Other]), cx);
            assert_eq!(s.allowed_catalog_ids().as_slice(), ["acme/z"]);
        });
    }

    #[gpui::test]
    fn latest_view_title_badge_matches_backend_total_and_clears_sidebar_on_leave(
        cx: &mut TestAppContext,
    ) {
        use crate::test_support::wait_until;

        cx.executor().allow_parking();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);

        // Populate core catalog with items dated in the 7d/30d window
        let now_ymd = yezi_core::date_utils::format_epoch_secs_ymd(
            (yezi_core::date_utils::today_days() - 1) * 86_400,
        );
        let items: Vec<CatalogItem> = (0..5)
            .map(|i| CatalogItem {
                id: format!("acme/app-{i}"),
                name: format!("App {i}"),
                owner: "acme".to_string(),
                repo: format!("app-{i}"),
                icon: String::new(),
                icon_bg: String::new(),
                description: format!("Desc {i}"),
                description_en: Some(format!("Desc {i}")),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                aliases: vec![],
                alternatives: vec![],
                default_version: "1.0.0".to_string(),
                added_at: Some(now_ymd.clone()),
                released_at: (i == 4).then(|| now_ymd.clone()),
                license: "MIT".to_string(),
                stars: 100 + i as u64,
                forks: 2,
                is_verified: true,
                homepage: None,
                install_dirs: vec![],
                search_subdirs: vec![],
                publishers: vec![],
                platforms: if i < 2 {
                    vec!["windows".to_string()]
                } else {
                    vec!["linux".to_string()]
                },
                identifiers: Default::default(),
            })
            .collect();
        core.state.catalog.set_collected_items(items.clone());

        let ((store, view), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                YeziGlobal::init(cx, Arc::clone(&core), tokio);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    let summaries = core.state.catalog.merged_summaries();
                    s.catalog.set_full_catalog_apps(summaries);
                    s.navigate(ViewType::Latest, cx);
                });

                let st_win = store.clone();

                let v = cx.new(|cx| LatestView::new(st_win, window, cx));

                ((store, v.clone()), Root::new(v, window, cx))
            });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1000.0), px(720.0)));
        cx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // Switch to 7d window -> total_count matches core response
        view.update(&mut vcx, |v, cx| {
            v.set_window(LatestTimeWindow::Days7, cx);
        });
        wait_until(cx, |cx| !view.read(cx).loading);
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        cx.read(|cx| {
            let s = store.read(cx);
            let allowed = s.allowed_catalog_ids().as_ref().clone();
            let core_res = core
                .catalog()
                .get_latest_catalog_apps(
                    LatestWindow::Days7,
                    Some(1),
                    Some(20),
                    Some(allowed),
                    None,
                )
                .unwrap();
            assert_eq!(view.read(cx).total_count(), Some(core_res.total));
            // Sidebar platform counts reflect the window's matched_ids
            let sb_counts = s.sidebar_platform_counts();
            assert_eq!(sb_counts.windows, 2);
            assert_eq!(sb_counts.linux, 3);
        });

        // 最近更新只取有近期发布日期的条目，计数与 core 回包一致（内置清单也带发布日期，不写死数量）
        view.update(&mut vcx, |v, cx| {
            v.set_window(LatestTimeWindow::Released, cx);
        });
        wait_until(cx, |cx| !view.read(cx).loading);
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            let allowed = store.read(cx).allowed_catalog_ids().as_ref().clone();
            let core_res = core
                .catalog()
                .get_latest_catalog_apps(
                    LatestWindow::RecentReleases,
                    Some(1),
                    Some(20),
                    Some(allowed),
                    None,
                )
                .unwrap();
            let view = view.read(cx);
            assert_eq!(view.total_count(), Some(core_res.total));
            assert_eq!(view.matched_ids, core_res.matched_ids);
            let matched = view.matched_ids.as_deref().unwrap();
            assert!(matched.iter().any(|id| id == "acme/app-4"));
            assert!(!matched.iter().any(|id| id == "acme/app-0"));
        });
        // 同 ID 的目录替换也要重新分页，并撤下已无正式版的应用。
        let prior = view.read_with(&vcx, |v, _| v.gen_seq);
        let delayed = core
            .catalog()
            .get_latest_catalog_apps(LatestWindow::RecentReleases, Some(1), Some(20), None, None)
            .unwrap();
        let mut replaced = items;
        replaced[0].released_at = replaced[4].released_at.take();
        core.state.catalog.set_collected_items(replaced);
        store.update(&mut vcx, |s, cx| {
            s.catalog
                .set_full_catalog_apps(core.state.catalog.merged_summaries());
            cx.notify();
        });
        wait_until(cx, |cx| !view.read(cx).loading);
        view.update(&mut vcx, |v, cx| {
            assert_ne!(v.gen_seq, prior);
            let current = v.matched_ids.clone();
            let count = v.total_count();
            v.finish_page(1, prior, Ok(delayed), cx);
            v.finish_page(2, prior, Err("obsolete".into()), cx);
            assert_eq!(v.matched_ids, current);
            assert_eq!(v.total_count(), count);
            assert!(!v.error && !v.loading);
            v.finish_page(1, v.gen_seq, Err("current".into()), cx);
            assert!(v.error && !v.loading);
            v.retry(cx);
        });
        wait_until(cx, |cx| !view.read(cx).loading);
        assert!(!view.read_with(&vcx, |v, _| v.error));
        cx.read(|cx| {
            let matched = view.read(cx).matched_ids.as_deref().unwrap();
            assert!(matched.iter().any(|id| id == "acme/app-0"));
            assert!(!matched.iter().any(|id| id == "acme/app-4"));
        });
        view.update(&mut vcx, |v, cx| {
            v.set_window(LatestTimeWindow::Days7, cx);
        });
        wait_until(cx, |cx| !view.read(cx).loading);

        crate::frame_trace::enable_for_test();
        store.update(&mut vcx, |s, cx| {
            s.confirm_platform_other_ids(&["outside/repo".to_owned()], cx);
        });
        assert_eq!(crate::frame_trace::value("filter.latest"), 0);
        assert_eq!(crate::frame_trace::value("request.latest"), 0);
        assert_eq!(view.read_with(&vcx, |v, _| v.total_count()), Some(5));

        // 第一页加载后，末项的 Star 变化使它跨页，新一页仍应返回尚未显示的应用。
        let mut crossing: Vec<_> = (0..21)
            .map(|i| {
                let mut app = core.state.catalog.get_catalog_item("acme/app-0").unwrap();
                app.repo = format!("cross-{i}");
                app.id = format!("acme/cross-{i}");
                app.stars = 100 - i;
                app
            })
            .collect();
        core.state.catalog.set_collected_items(crossing.clone());
        store.update(&mut vcx, |s, cx| {
            s.catalog
                .set_full_catalog_apps(core.state.catalog.merged_summaries());
            cx.notify();
        });
        wait_until(cx, |cx| {
            !view.read(cx).loading && view.read(cx).total_count() == Some(21)
        });
        crossing[19].stars = 0;
        core.state.catalog.set_collected_items(crossing);
        view.update(&mut vcx, |v, cx| v.load_more(cx));
        wait_until(cx, |cx| !view.read(cx).loading);
        assert_eq!(view.read_with(&vcx, |v, _| v.fetched_apps.len()), 21);

        // Empty platform filter passes Some(vec![]) -> total == 0 & FilterEmptyState
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(BTreeSet::new(), cx);
        });
        wait_until(cx, |cx| !view.read(cx).loading);
        cx.read(|cx| {
            let allowed = store.read(cx).allowed_catalog_ids();
            assert!(allowed.is_empty());
            assert_eq!(view.read(cx).total_count(), Some(0));
        });

        // Leaving Latest clears view_platform_counts slot back to full catalog
        store.update(&mut vcx, |s, cx| {
            s.navigate(ViewType::Home, cx);
        });
        cx.read(|cx| {
            assert!(store
                .read(cx)
                .platform_filter
                .view_platform_counts
                .is_none());
        });
    }
}
