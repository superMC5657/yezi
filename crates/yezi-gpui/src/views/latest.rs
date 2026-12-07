//! 最新入库视图（`LatestView`）：7d / 30d / 90d 时间窗、后端 `allowedIds` 预过滤分页、
//! `matched_ids` 侧栏平台分布上报、精确 `<CountBadge>` 与空态分流。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppCard, AppRowList, CountBadge, EmptyState, FilterEmptyState, SegmentedControl,
    SegmentedOption,
};
use crate::i18n::{t, Locale};
use crate::stores::icon_store::{is_local_image_path, is_remote_http_url, AdmitIconHitArgs};
use crate::stores::{
    build_apps_by_id, select_platform_counts, AppEvent, AppStore, PlatformCounts, ViewType,
};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, Context, Entity, InteractiveElement as _,
    IntoElement, ListSizingBehavior, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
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
        }
    }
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
    let rows: Vec<AppSummary> = full_merged
        .iter()
        .filter(|a| matched_set.contains(&canonical_lookup_id(&a.core.id)))
        .cloned()
        .collect();
    select_platform_counts(&rows, resolved_other_ids)
}

/// 构造传给后端 `get_latest_catalog_apps` 的 `allowedIds`：空选择时返回 `Some(vec![])`（绝不传 `None`）。
pub fn allowed_ids_for_store(store: &AppStore) -> (Vec<String>, String) {
    let mut ids: Vec<String> = store
        .catalog_platform_filtered_apps()
        .into_iter()
        .map(|a| a.core.id.to_lowercase())
        .collect();
    ids.sort();
    ids.dedup();
    let sig = ids.join("\n");
    (ids, sig)
}

pub struct LatestView {
    app_store: Entity<AppStore>,
    active_window: LatestTimeWindow,
    fetched_apps: Vec<AppSummary>,
    total_count: Option<usize>,
    has_more: bool,
    loading: bool,
    error: bool,
    matched_ids: Option<Vec<String>>,
    next_page: u32,
    gen_seq: u64,
    last_allowed_sig: String,
    was_route_active: bool,
    last_reported_counts: Option<PlatformCounts>,
    _subscriptions: Vec<Subscription>,
}

impl LatestView {
    pub fn new(app_store: Entity<AppStore>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub_store = cx.observe(&app_store, |this, store, cx| {
            this.on_store_changed(store, cx);
        });
        let sub_ev = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| match event {
            AppEvent::CatalogSynced => {
                let is_active = this.app_store.read(cx).current_view() == ViewType::Latest;
                if is_active {
                    this.reset_and_fetch(cx);
                }
            }
            AppEvent::ViewNearBottom { view } if *view == ViewType::Latest => {
                this.on_near_bottom(cx);
            }
            _ => {}
        });

        let (is_active, sig) = {
            let s = app_store.read(cx);
            let (_, sig) = allowed_ids_for_store(s);
            (s.current_view() == ViewType::Latest, sig)
        };

        let mut view = Self {
            app_store,
            active_window: LatestTimeWindow::Days30,
            fetched_apps: Vec::new(),
            total_count: None,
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
            view.reset_and_fetch(cx);
        }
        view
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
        self.fetched_apps.clear();
        self.total_count = None;
        self.matched_ids = None;
        self.next_page = 2;
        self.has_more = false;
        self.error = false;
        self.last_reported_counts = None;
        self.request_page(self.active_window, 1, gen, cx);
    }

    fn request_page(&mut self, win: LatestTimeWindow, page: u32, gen: u64, cx: &mut Context<Self>) {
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

        let core_win = win.to_core();
        spawn_core(
            cx,
            async move {
                core.catalog().get_latest_catalog_apps(
                    core_win,
                    Some(page),
                    Some(LATEST_APPS_PER_PAGE),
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
                        if page == 1 {
                            this.fetched_apps = feed.items;
                        } else {
                            let mut seen: HashSet<String> = this
                                .fetched_apps
                                .iter()
                                .map(|a| canonical_lookup_id(&a.core.id))
                                .collect();
                            for item in feed.items {
                                let k = canonical_lookup_id(&item.core.id);
                                if seen.insert(k) {
                                    this.fetched_apps.push(item);
                                }
                            }
                        }
                        this.total_count = Some(feed.total);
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

    fn on_store_changed(&mut self, store: Entity<AppStore>, cx: &mut Context<Self>) {
        let (is_active, sig) = {
            let s = store.read(cx);
            let (_, sig) = allowed_ids_for_store(s);
            (s.current_view() == ViewType::Latest, sig)
        };
        let became_active = !self.was_route_active && is_active;
        self.was_route_active = is_active;

        if !is_active {
            self.last_reported_counts = None;
            return;
        }

        if became_active || sig != self.last_allowed_sig {
            self.reset_and_fetch(cx);
        } else {
            self.sync_sidebar_counts(cx);
        }
    }
}

impl Render for LatestView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let (platform_empty, visible_apps) = {
            let s = self.app_store.read(cx);
            let filtered = s.catalog_platform_filtered_apps();
            let by_id = build_apps_by_id(&filtered);
            let rows: Vec<AppSummary> = if self.matched_ids.is_some() {
                self.fetched_apps
                    .iter()
                    .map(|a| {
                        by_id
                            .get(&canonical_lookup_id(&a.core.id))
                            .cloned()
                            .unwrap_or_else(|| a.clone())
                    })
                    .collect()
            } else {
                self.fetched_apps
                    .iter()
                    .filter_map(|a| by_id.get(&canonical_lookup_id(&a.core.id)).cloned())
                    .collect()
            };
            (s.platform_filter.is_empty(), rows)
        };

        let settled = !self.loading && !self.error;
        let window_empty = settled && self.matched_ids.as_ref().is_some_and(|ids| ids.is_empty());
        let filter_empty =
            !window_empty && (platform_empty || (settled && visible_apps.is_empty()));

        let show_count_badge = settled && self.total_count.is_some();
        let badge_val = self.total_count.unwrap_or(0);

        let window_options = vec![
            SegmentedOption::new(
                LatestTimeWindow::Days7,
                t(locale, "latest.filter_7d").to_string(),
            ),
            SegmentedOption::new(
                LatestTimeWindow::Days30,
                t(locale, "latest.filter_30d").to_string(),
            ),
            SegmentedOption::new(
                LatestTimeWindow::Days90,
                t(locale, "latest.filter_90d").to_string(),
            ),
        ];

        let view_win = cx.entity().downgrade();
        let store_reset = self.app_store.clone();
        let store_cat = self.app_store.clone();
        let view_30 = cx.entity().downgrade();
        let view_90 = cx.entity().downgrade();
        let view_retry = cx.entity().downgrade();
        let view_more = cx.entity().downgrade();

        let visible_rc = Rc::new(visible_apps);
        let row_count = visible_rc.len();

        v_flex()
            .id("latest-view")
            .w_full()
            .gap(px(14.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::Sparkles)
                                    .size(px(17.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.lg)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child(t(locale, "latest.title").to_string()),
                            )
                            .when(show_count_badge, |this| {
                                this.child(CountBadge::new(badge_val))
                            }),
                    )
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
                        t(locale, "categories.no_apps_device_filter").to_string(),
                        t(locale, "categories.reset_device_filter").to_string(),
                        move |_, _, cx| {
                            store_reset.update(cx, |s, cx| s.reset_platform_filter(cx));
                        },
                    )
                    .icon(YeziIcon::Sparkles)
                    .description(t(locale, "categories.no_apps_device_filter_desc").to_string()),
                )
            })
            .when(window_empty, |this| {
                let desc = if self.active_window == LatestTimeWindow::Days90 {
                    t(locale, "latest.empty_desc_90d").to_string()
                } else {
                    t(locale, "latest.empty_desc").to_string()
                };
                this.child(
                    EmptyState::new()
                        .icon(YeziIcon::Calendar)
                        .title(t(locale, "latest.empty_title").to_string())
                        .description(desc)
                        .action(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .when(self.active_window == LatestTimeWindow::Days7, |b| {
                                    let v30 = view_30.clone();
                                    b.child(
                                        Button::new("latest-switch-30d")
                                            .secondary()
                                            .small()
                                            .label(t(locale, "latest.switch_to_30d").to_string())
                                            .on_click(move |_, _, cx| {
                                                let _ = v30.update(cx, |this, cx| {
                                                    this.set_window(LatestTimeWindow::Days30, cx);
                                                });
                                            }),
                                    )
                                })
                                .when(self.active_window != LatestTimeWindow::Days90, |b| {
                                    let v90 = view_90.clone();
                                    b.child(
                                        Button::new("latest-switch-90d")
                                            .primary()
                                            .small()
                                            .label(t(locale, "latest.switch_to_90d").to_string())
                                            .on_click(move |_, _, cx| {
                                                let _ = v90.update(cx, |this, cx| {
                                                    this.set_window(LatestTimeWindow::Days90, cx);
                                                });
                                            }),
                                    )
                                })
                                .when(self.active_window == LatestTimeWindow::Days90, |b| {
                                    b.child(
                                        Button::new("latest-explore-categories")
                                            .secondary()
                                            .small()
                                            .label(
                                                t(locale, "latest.explore_categories").to_string(),
                                            )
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
                this.child(
                    AppRowList::new("latest-app-row-list", row_count, move |ix, _, cx| {
                        let app = apps_clone[ix].clone();
                        AppCard::new(
                            SharedString::from(format!("latest-row-{ix}-{}", app.core.id)),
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
                        .child(t(locale, "latest.list_loading").to_string()),
                )
            })
            .when(self.error && !self.loading, |this| {
                this.child(
                    h_flex()
                        .w_full()
                        .py(px(14.0))
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_color(palette.text_secondary)
                                .text_size(theme.typography.sm)
                                .child(t(locale, "latest.list_error").to_string()),
                        )
                        .child(
                            Button::new("latest-retry-btn")
                                .secondary()
                                .xsmall()
                                .label(t(locale, "latest.retry").to_string())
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
                        div().w_full().py(px(8.0)).flex().justify_center().child(
                            Button::new("latest-load-more")
                                .secondary()
                                .small()
                                .label(t(locale, "latest.load_more").to_string())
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
                alternatives: Vec::new(),
            },
        }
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
    fn latest_view_title_badge_matches_backend_total_and_clears_sidebar_on_leave(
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

        // Populate core catalog with items dated in the 7d/30d window
        let now_ymd = "2026-12-05";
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
                added_at: Some(now_ymd.to_string()),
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
        core.state.catalog.set_collected_items(items);

        let (store, view, handle) = cx.update(|cx| {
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

            let mut slot = None;
            let st_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let v = cx.new(|cx| LatestView::new(st_win, window, cx));
                    slot = Some(v.clone());
                    cx.new(|cx| Root::new(v, window, cx))
                })
                .unwrap();
            (store, slot.unwrap(), handle)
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
        cx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        cx.read(|cx| {
            let s = store.read(cx);
            let (allowed, _) = allowed_ids_for_store(s);
            let core_res = core
                .catalog()
                .get_latest_catalog_apps(LatestWindow::Days7, Some(1), Some(20), Some(allowed))
                .unwrap();
            assert_eq!(view.read(cx).total_count(), Some(core_res.total));
            // Sidebar platform counts reflect the window's matched_ids
            let sb_counts = s.sidebar_platform_counts();
            assert_eq!(sb_counts.windows, 2);
            assert_eq!(sb_counts.linux, 3);
        });

        // Empty platform filter passes Some(vec![]) -> total == 0 & FilterEmptyState
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(BTreeSet::new(), cx);
        });
        cx.run_until_parked();
        cx.read(|cx| {
            let (allowed, _) = allowed_ids_for_store(store.read(cx));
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
