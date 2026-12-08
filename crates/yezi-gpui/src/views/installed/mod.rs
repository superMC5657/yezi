//! 我的应用视图（`InstalledView`）：合并展示已安装应用与可用更新（ADR-0022）、
//! 实时联动筛选签（`全部 / 更新 / 锁定 / 已隐藏 / 下载`，`已隐藏` 仅在存在隐藏项时出现）、流式更新检查横幅、
//! 在途下载任务管理、行内版本编辑/探测、更新日志抽屉与批量更新。

pub mod changelog_drawer;
pub mod check_progress_banner;
pub mod download_task_row;
pub mod inline_version_editor;
pub mod installed_row;
pub mod manage_model;

use crate::assets::YeziIcon;
use crate::components::{
    CountBadge, EmptyState, FilterEmptyState, SegmentedControl, SegmentedOption, SegmentedSize,
};
use crate::i18n::{t, Locale};
use crate::stores::{
    build_apps_by_id, resolve_installed_platform_rows, select_platform_counts, AppStore, OpenModal,
    PlatformCounts, ViewFocus, ViewType,
};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use check_progress_banner::render_check_progress_banner;
use download_task_row::render_download_task_row;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, AsyncApp, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Task, WeakEntity, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use inline_version_editor::InlineVersionEditor;
use installed_row::{
    render_installed_row, ConfirmActionKind, InstalledRowCallbacks, InstalledRowProps,
};
use manage_model::{
    build_catalog_lookup, build_rules_map, build_updates_map, compute_installed_stats,
    filter_and_sort_download_tasks, filter_and_sort_installed_apps, matches_installed_search,
    select_platform_scope_apps, select_updatable_installed, InstalledFilterTabId,
    InstalledSortOrder,
};
use std::rc::Rc;
use std::time::Duration;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{AppCore, AppSummary};

/// 「我的应用」视图组件。
pub struct InstalledView {
    app_store: Entity<AppStore>,
    active_tab: InstalledFilterTabId,
    search_query: String,
    search_input: Entity<InputState>,
    sort_order: InstalledSortOrder,
    expanded_changelog_id: Option<String>,
    pending_confirm: Option<(ConfirmActionKind, String)>,
    confirm_timer: Option<Task<()>>,
    copied_id: Option<String>,
    copy_timer: Option<Task<()>>,
    active_editor: Option<Entity<InlineVersionEditor>>,
    last_reported_counts: Option<PlatformCounts>,
    _subscriptions: Vec<Subscription>,
}

impl InstalledView {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::current(cx);
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "installed.search_placeholder"))
        });

        let sub_input = cx.subscribe_in(
            &search_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    let next = state.read(cx).value().to_string();
                    if this.search_query != next {
                        this.search_query = next;
                        cx.notify();
                    }
                }
            },
        );

        let sub_store = cx.observe_in(&app_store, window, |this, _, window, cx| {
            this.consume_updates_focus_if_pending(window, cx);
            this.report_counts_if_needed(cx);
            cx.notify();
        });

        let store_for_release = app_store.clone();
        cx.on_release(move |_, cx| {
            store_for_release.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Installed, None, cx);
            });
        })
        .detach();

        let mut view = Self {
            app_store,
            active_tab: InstalledFilterTabId::All,
            search_query: String::new(),
            search_input,
            sort_order: InstalledSortOrder::Recent,
            expanded_changelog_id: None,
            pending_confirm: None,
            confirm_timer: None,
            copied_id: None,
            copy_timer: None,
            active_editor: None,
            last_reported_counts: None,
            _subscriptions: vec![sub_input, sub_store],
        };
        view.consume_updates_focus_if_pending(window, cx);
        view.report_counts_if_needed(cx);
        view
    }

    pub fn active_tab(&self) -> InstalledFilterTabId {
        self.active_tab
    }

    pub fn set_active_tab(&mut self, tab: InstalledFilterTabId, cx: &mut Context<Self>) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.report_counts_if_needed(cx);
            cx.notify();
        }
    }

    pub fn set_search_query_for_test(
        &mut self,
        query: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let q: String = query.into();
        self.search_query = q.clone();
        self.search_input.update(cx, |s, cx| {
            s.set_value(q, window, cx);
        });
        cx.notify();
    }

    fn consume_updates_focus_if_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_focus = self.app_store.read(cx).navigation.view_focus == Some(ViewFocus::Updates);
        if has_focus {
            self.app_store.update(cx, |s, _| {
                if s.navigation.view_focus == Some(ViewFocus::Updates) {
                    s.navigation.view_focus = None;
                }
            });
            self.active_tab = InstalledFilterTabId::Updatable;
            self.search_query.clear();
            self.search_input.update(cx, |s, cx| {
                s.set_value(String::new(), window, cx);
            });
        }
    }

    fn report_counts_if_needed(&mut self, cx: &mut Context<Self>) {
        let store = self.app_store.read(cx);
        if store.current_view() != ViewType::Installed {
            // 离页时 store 已清空本视图上报；复位本地缓存，确保回到本页时重新上报。
            self.last_reported_counts = None;
            return;
        }
        let rules_by_id = build_rules_map(&store.library.update_rules);
        let apps_by_id = build_apps_by_id(&store.catalog.full_merged_catalog_apps);
        let visible_installed = select_platform_scope_apps(
            &store.library.installed_apps,
            &rules_by_id,
            self.active_tab,
        );
        let rows = resolve_installed_platform_rows(
            &visible_installed,
            &apps_by_id,
            &store.library.installed_hydrated_by_id,
            crate::stores::host_platform(),
        );
        let summaries: Vec<AppSummary> = rows
            .into_iter()
            .map(|r| AppSummary {
                core: AppCore {
                    id: r.id,
                    name: String::new(),
                    description_en: None,
                    owner: String::new(),
                    repo: String::new(),
                    icon: String::new(),
                    icon_bg: String::new(),
                    description: String::new(),
                    stars: 0,
                    forks: 0,
                    license: String::new(),
                    latest_version: String::new(),
                    category: String::new(),
                    category_name: String::new(),
                    is_verified: false,
                    forge: None,
                    forge_host: None,
                    homepage: None,
                    platforms: r.platforms,
                    is_cataloged: None,
                    source: None,
                    status: None,
                    added_at: None,
                    alternatives: Vec::new(),
                },
            })
            .collect();
        let counts = select_platform_counts(&summaries, &store.platform_filter.resolved_other_ids);
        if self.last_reported_counts != Some(counts) {
            self.last_reported_counts = Some(counts);
            self.app_store.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Installed, Some(counts), cx);
            });
        }
    }

    fn trigger_confirm(&mut self, kind: ConfirmActionKind, app_id: &str, cx: &mut Context<Self>) {
        self.pending_confirm = Some((kind, app_id.to_string()));
        self.confirm_timer = Some(cx.spawn(
            async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = this.update(cx, |v, cx| {
                    v.pending_confirm = None;
                    cx.notify();
                });
            },
        ));
        cx.notify();
    }

    fn cancel_confirm(&mut self, cx: &mut Context<Self>) {
        self.confirm_timer = None;
        if self.pending_confirm.take().is_some() {
            cx.notify();
        }
    }

    fn mark_copied(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.copied_id = Some(app_id.to_string());
        let id_owned = app_id.to_string();
        self.copy_timer = Some(
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = this.update(cx, |v, cx| {
                    if v.copied_id.as_deref() == Some(id_owned.as_str()) {
                        v.copied_id = None;
                        cx.notify();
                    }
                });
            }),
        );
        cx.notify();
    }

    fn start_edit_version(
        &mut self,
        app_id: &str,
        initial_version: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.app_store.clone();
        let weak_view = cx.weak_entity();
        let weak_view_cancel = cx.weak_entity();
        let editor = cx.new(|cx| {
            InlineVersionEditor::new(
                app_id.to_string(),
                initial_version.to_string(),
                move |id, ver, _window, cx| {
                    store.update(cx, |s, cx| {
                        s.set_app_version(id, ver, cx);
                    });
                    let _ = weak_view.update(cx, |v, cx| {
                        v.active_editor = None;
                        cx.notify();
                    });
                },
                move |_window, cx| {
                    let _ = weak_view_cancel.update(cx, |v, cx| {
                        v.active_editor = None;
                        cx.notify();
                    });
                },
                window,
                cx,
            )
        });
        self.active_editor = Some(editor);
        cx.notify();
    }
}

impl Render for InstalledView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let (
            total_installed_count,
            filtered_installed,
            filtered_updates,
            update_rules,
            catalog_apps,
            download_tasks,
            is_checking,
            is_updating_all,
            check_progress,
            installing_ids,
            uninstalling_ids,
            load_error,
            platform_empty,
        ) = {
            let store = self.app_store.read(cx);
            (
                store.library.installed_apps.len(),
                store.filtered_installed_apps(),
                store.filtered_updates(),
                store.library.update_rules.clone(),
                store.catalog.full_merged_catalog_apps.clone(),
                store.downloads.tasks().to_vec(),
                store.library.is_checking_updates,
                store.library.is_updating_all,
                store.library.update_check_progress.clone(),
                store.library.installing_app_ids.clone(),
                store.library.uninstalling_app_ids.clone(),
                store.library.install_load_error.clone(),
                store.platform_filter.selected_platforms.is_empty(),
            )
        };

        let catalog_by_id = build_catalog_lookup(&catalog_apps);
        let rules_by_id = build_rules_map(&update_rules);
        let updates_by_id = build_updates_map(&filtered_updates);

        let search_matched_apps: Vec<_> = filtered_installed
            .iter()
            .filter(|a| matches_installed_search(a, &catalog_by_id, &self.search_query))
            .cloned()
            .collect();
        let stats = compute_installed_stats(&search_matched_apps, &rules_by_id, &updates_by_id);
        let updatable_targets =
            select_updatable_installed(&filtered_installed, &rules_by_id, &updates_by_id);
        let has_updates = !updatable_targets.is_empty();

        let visible_downloads = filter_and_sort_download_tasks(&download_tasks, &self.search_query);
        let has_finished_downloads = download_tasks.iter().any(|t| t.status.is_terminal());
        let visible_apps = filter_and_sort_installed_apps(
            &filtered_installed,
            &catalog_by_id,
            &rules_by_id,
            &updates_by_id,
            self.active_tab,
            &self.search_query,
            self.sort_order,
        );

        // 0/6 全不选时恒给出重置入口（优先于「暂无已安装应用」引导）。
        let is_platform_filtered_empty =
            filtered_installed.is_empty() && (total_installed_count > 0 || platform_empty);
        let show_filter_bar = !filtered_installed.is_empty()
            || is_platform_filtered_empty
            || !download_tasks.is_empty();

        let store_scan = self.app_store.clone();
        let store_rules = self.app_store.clone();
        let store_check = self.app_store.clone();
        let store_batch = self.app_store.clone();
        let store_share = self.app_store.clone();
        let share_ids: Vec<String> = filtered_installed
            .iter()
            .filter(|a| {
                !rules_by_id
                    .get(&canonical_lookup_id(&a.app_id))
                    .is_some_and(|r| r.is_hidden)
            })
            .map(|a| a.app_id.clone())
            .collect();

        let view_weak_tab = cx.weak_entity();
        let view_weak_clear = cx.weak_entity();
        let view_weak_clear2 = cx.weak_entity();
        let view_weak_reset = cx.weak_entity();
        let view_weak_sort = cx.weak_entity();

        let row_callbacks = InstalledRowCallbacks {
            on_start_edit_version: {
                let w = cx.weak_entity();
                Rc::new(move |id, ver, window, cx| {
                    let _ = w.update(cx, |v, cx| v.start_edit_version(id, ver, window, cx));
                })
            },
            on_copy_path: {
                let w = cx.weak_entity();
                Rc::new(move |id, _, cx| {
                    let _ = w.update(cx, |v, cx| v.mark_copied(id, cx));
                })
            },
            on_toggle_changelog: {
                let w = cx.weak_entity();
                Rc::new(move |id, cx| {
                    let _ = w.update(cx, |v, cx| {
                        if v.expanded_changelog_id.as_deref() == Some(id) {
                            v.expanded_changelog_id = None;
                        } else {
                            v.expanded_changelog_id = Some(id.to_string());
                        }
                        cx.notify();
                    });
                })
            },
            on_trigger_confirm: {
                let w = cx.weak_entity();
                Rc::new(move |kind, id, cx| {
                    let _ = w.update(cx, |v, cx| v.trigger_confirm(kind, id, cx));
                })
            },
            on_cancel_confirm: {
                let w = cx.weak_entity();
                Rc::new(move |cx| {
                    let _ = w.update(cx, |v, cx| v.cancel_confirm(cx));
                })
            },
        };

        let body: AnyElement = if self.active_tab == InstalledFilterTabId::Downloads {
            if visible_downloads.is_empty() {
                if download_tasks.is_empty() {
                    EmptyState::new()
                        .title(t(locale, "installed.downloads_empty_title"))
                        .icon(YeziIcon::DownloadCloud)
                        .description(t(locale, "installed.downloads_empty_desc"))
                        .into_any_element()
                } else {
                    EmptyState::new()
                        .title(t(locale, "installed.no_match_title"))
                        .icon(YeziIcon::Search)
                        .description(t(locale, "installed.no_match_desc"))
                        .action(
                            Button::new("installed-dl-clear-search")
                                .secondary()
                                .xsmall()
                                .compact()
                                .label(t(locale, "installed.clear_search"))
                                .on_click(move |_, window, cx| {
                                    let _ = view_weak_clear.update(cx, |v, cx| {
                                        v.set_search_query_for_test("", window, cx);
                                    });
                                }),
                        )
                        .into_any_element()
                }
            } else {
                v_flex()
                    .w_full()
                    .rounded(theme.radii.lg)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_card)
                    .overflow_hidden()
                    .children(visible_downloads.iter().map(|task| {
                        let icon = catalog_by_id
                            .get(&task.app_id)
                            .map(|s| s.core.icon.as_str());
                        render_download_task_row(task, icon, self.app_store.clone(), locale, theme)
                    }))
                    .into_any_element()
            }
        } else if filtered_installed.is_empty() && load_error.is_some() {
            let err_text = load_error.unwrap_or_default();
            let store_retry = self.app_store.clone();
            EmptyState::new()
                .title(t(locale, "installed.load_failed_title"))
                .icon(YeziIcon::AlertTriangle)
                .description(crate::i18n::t_args(
                    locale,
                    "installed.load_failed_desc",
                    &[("error", err_text.as_str())],
                ))
                .action(
                    Button::new("installed-retry-load")
                        .secondary()
                        .small()
                        .icon(Icon::new(YeziIcon::RotateCcw).size(px(13.0)))
                        .label(t(locale, "installed.retry_load"))
                        .on_click(move |_, _, cx| {
                            store_retry.update(cx, |s, cx| s.refresh_installed_apps(cx));
                        }),
                )
                .into_any_element()
        } else if is_platform_filtered_empty {
            let store_reset = self.app_store.clone();
            FilterEmptyState::new(
                "installed-platform-empty-reset",
                t(locale, "installed.filter_empty_title").to_string(),
                t(locale, "installed.reset_device_filter").to_string(),
                move |_, _, cx| {
                    store_reset.update(cx, |s, cx| s.reset_platform_filter(cx));
                },
            )
            .icon(YeziIcon::Package)
            .description(t(locale, "installed.filter_empty_desc").to_string())
            .into_any_element()
        } else if filtered_installed.is_empty() {
            let store_empty_scan = self.app_store.clone();
            let store_empty_discover = self.app_store.clone();
            EmptyState::new()
                .title(t(locale, "installed.empty_title"))
                .icon(YeziIcon::FolderOpen)
                .description(t(locale, "installed.empty_desc"))
                .action(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Button::new("installed-empty-scan")
                                .secondary()
                                .small()
                                .icon(Icon::new(YeziIcon::ScanLine).size(px(14.0)))
                                .label(t(locale, "installed.scan_local_apps"))
                                .on_click(move |_, _, cx| {
                                    store_empty_scan.update(cx, |s, cx| {
                                        s.open_modal(OpenModal::AppImport, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("installed-empty-discover")
                                .ghost()
                                .small()
                                .icon(Icon::new(YeziIcon::Compass).size(px(14.0)))
                                .label(t(locale, "nav.items.home"))
                                .on_click(move |_, _, cx| {
                                    store_empty_discover.update(cx, |s, cx| {
                                        s.navigate(ViewType::Home, cx);
                                    });
                                }),
                        ),
                )
                .into_any_element()
        } else if visible_apps.is_empty()
            && self.active_tab == InstalledFilterTabId::Hidden
            && self.search_query.trim().is_empty()
        {
            EmptyState::new()
                .title(t(locale, "installed.hidden_empty_title"))
                .icon(YeziIcon::EyeOff)
                .into_any_element()
        } else if visible_apps.is_empty()
            && self.active_tab == InstalledFilterTabId::Updatable
            && self.search_query.trim().is_empty()
        {
            if is_checking {
                EmptyState::new()
                    .title(t(locale, "installed.stream_checking_title"))
                    .icon(YeziIcon::LoaderCircle)
                    .into_any_element()
            } else {
                EmptyState::new()
                    .title(t(locale, "installed.all_latest_title"))
                    .icon(YeziIcon::CheckCircle2)
                    .into_any_element()
            }
        } else if visible_apps.is_empty() {
            EmptyState::new()
                .title(t(locale, "installed.no_match_title"))
                .icon(YeziIcon::Search)
                .description(t(locale, "installed.no_match_desc"))
                .action(
                    Button::new("installed-reset-filters")
                        .secondary()
                        .xsmall()
                        .compact()
                        .label(t(locale, "installed.reset_filters"))
                        .on_click(move |_, window, cx| {
                            let _ = view_weak_reset.update(cx, |v, cx| {
                                v.active_tab = InstalledFilterTabId::All;
                                v.set_search_query_for_test("", window, cx);
                            });
                        }),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .rounded(theme.radii.lg)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.bg_card)
                .overflow_hidden()
                .children(visible_apps.iter().map(|app| {
                    let key = canonical_lookup_id(&app.app_id);
                    let rule = rules_by_id.get(&key);
                    let update = updates_by_id.get(&key);
                    let pending_confirm = self
                        .pending_confirm
                        .as_ref()
                        .filter(|(_, id)| id == &app.app_id)
                        .map(|(k, _)| *k);
                    render_installed_row(
                        InstalledRowProps {
                            app,
                            catalog_by_id: &catalog_by_id,
                            rule,
                            update,
                            is_changelog_open: update.is_some()
                                && self.expanded_changelog_id.as_deref()
                                    == Some(app.app_id.as_str()),
                            is_copied: self.copied_id.as_deref() == Some(app.app_id.as_str()),
                            is_updating_row: installing_ids.contains(&key),
                            is_uninstalling: uninstalling_ids.contains(&key),
                            is_checking_or_updating_all: is_checking || is_updating_all,
                            pending_confirm,
                            active_editor: self.active_editor.as_ref(),
                        },
                        row_callbacks.clone(),
                        self.app_store.clone(),
                        locale,
                        theme,
                        cx,
                    )
                }))
                .into_any_element()
        };

        let store_clear_dl = self.app_store.clone();
        let search_clear_btn_visible = !self.search_query.is_empty();

        v_flex()
            .id("installed-view-root")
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
                                Icon::new(YeziIcon::Package)
                                    .size(px(17.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.lg)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "installed.title_label").to_string()),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_wrap()
                            .child(
                                Button::new("installed-scan-local-btn")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .icon(Icon::new(YeziIcon::ScanLine).size(px(13.0)))
                                    .label(t(locale, "installed.scan_local_apps"))
                                    .tooltip(t(locale, "installed.scan_local_tooltip"))
                                    .on_click(move |_, _, cx| {
                                        store_scan.update(cx, |s, cx| {
                                            s.open_modal(OpenModal::AppImport, cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("installed-rules-btn")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .icon(Icon::new(YeziIcon::Shield).size(px(13.0)))
                                    .label(t(locale, "installed.rules"))
                                    .child(CountBadge::new(update_rules.len()).hide_zero(true))
                                    .tooltip(t(locale, "installed.rules_tooltip"))
                                    .on_click(move |_, _, cx| {
                                        store_rules.update(cx, |s, cx| {
                                            s.open_modal(OpenModal::RulesManager, cx);
                                        });
                                    }),
                            )
                            .when(!share_ids.is_empty(), |this| {
                                let ids = share_ids.clone();
                                this.child(
                                    Button::new("installed-share-btn")
                                        .ghost()
                                        .xsmall()
                                        .compact()
                                        .icon(Icon::new(YeziIcon::Share2).size(px(13.0)))
                                        .tooltip(t(locale, "installed.share_collection_tooltip"))
                                        .on_click(move |_, _, cx| {
                                            store_share.update(cx, |s, cx| {
                                                s.open_modal(
                                                    OpenModal::CollectionShare {
                                                        app_ids: ids.clone(),
                                                    },
                                                    cx,
                                                );
                                            });
                                        }),
                                )
                            })
                            .child(
                                Button::new("installed-check-updates-btn")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .disabled(is_checking || is_updating_all)
                                    .icon(Icon::new(YeziIcon::RotateCcw).size(px(13.0)))
                                    .label(if is_checking {
                                        t(locale, "installed.checking")
                                    } else {
                                        t(locale, "installed.check_updates")
                                    })
                                    .tooltip(t(locale, "installed.check_tooltip"))
                                    .on_click(move |_, _, cx| {
                                        store_check.update(cx, |s, cx| {
                                            s.check_for_updates_and_refresh(cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("installed-update-all-btn")
                                    .primary()
                                    .xsmall()
                                    .compact()
                                    .disabled(!has_updates || is_updating_all || is_checking)
                                    .icon(Icon::new(YeziIcon::DownloadCloud).size(px(13.0)))
                                    .label(if is_updating_all {
                                        t(locale, "installed.updating_all")
                                    } else {
                                        t(locale, "installed.update_all")
                                    })
                                    .on_click(move |_, _, cx| {
                                        let targets = updatable_targets.clone();
                                        store_batch.update(cx, |s, cx| {
                                            s.batch_update_all(targets, cx);
                                        });
                                    }),
                            ),
                    ),
            )
            .when(is_checking, |this| {
                this.child(render_check_progress_banner(
                    check_progress.as_ref(),
                    locale,
                    theme,
                ))
            })
            .when(show_filter_bar, |this| {
                this.child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .flex_wrap()
                        .child(
                            SegmentedControl::new(
                                "installed-filter-tabs",
                                self.active_tab.key(),
                                {
                                    let mut tabs = vec![
                                        SegmentedOption::new(
                                            InstalledFilterTabId::All.key(),
                                            t(locale, "installed.filter_all"),
                                        )
                                        .count(stats.all_count),
                                        SegmentedOption::new(
                                            InstalledFilterTabId::Updatable.key(),
                                            t(locale, "installed.filter_updatable"),
                                        )
                                        .count(stats.updatable_count),
                                        SegmentedOption::new(
                                            InstalledFilterTabId::Frozen.key(),
                                            t(locale, "installed.filter_frozen"),
                                        )
                                        .count(stats.frozen_count),
                                    ];
                                    if stats.hidden_count > 0
                                        || self.active_tab == InstalledFilterTabId::Hidden
                                    {
                                        tabs.push(
                                            SegmentedOption::new(
                                                InstalledFilterTabId::Hidden.key(),
                                                t(locale, "installed.hidden"),
                                            )
                                            .count(stats.hidden_count),
                                        );
                                    }
                                    tabs.push(
                                        SegmentedOption::new(
                                            InstalledFilterTabId::Downloads.key(),
                                            t(locale, "installed.filter_downloads"),
                                        )
                                        .count(visible_downloads.len()),
                                    );
                                    tabs
                                },
                                move |tab_key, _, cx| {
                                    let _ = view_weak_tab.update(cx, |v, cx| {
                                        v.set_active_tab(
                                            InstalledFilterTabId::from_key(tab_key),
                                            cx,
                                        );
                                    });
                                },
                            )
                            .size(SegmentedSize::Compact),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(div().w(px(220.0)).child(
                                    Input::new(&self.search_input).xsmall().cleanable(false),
                                ))
                                .when(search_clear_btn_visible, |this| {
                                    this.child(
                                        Button::new("installed-search-clear")
                                            .ghost()
                                            .xsmall()
                                            .compact()
                                            .icon(Icon::new(YeziIcon::X).size(px(12.0)))
                                            .tooltip(t(locale, "installed.clear_search"))
                                            .on_click(move |_, window, cx| {
                                                let _ = view_weak_clear2.update(cx, |v, cx| {
                                                    v.set_search_query_for_test("", window, cx);
                                                });
                                            }),
                                    )
                                })
                                .when(
                                    self.active_tab == InstalledFilterTabId::Downloads
                                        && has_finished_downloads,
                                    |this| {
                                        let store_clear = store_clear_dl.clone();
                                        this.child(
                                            Button::new("installed-dl-clear-finished")
                                                .secondary()
                                                .xsmall()
                                                .compact()
                                                .label(t(
                                                    locale,
                                                    "installed.downloads_clear_finished",
                                                ))
                                                .on_click(move |_, _, cx| {
                                                    store_clear.update(cx, |s, cx| {
                                                        s.clear_finished_downloads(cx);
                                                    });
                                                }),
                                        )
                                    },
                                )
                                .when(self.active_tab != InstalledFilterTabId::Downloads, |this| {
                                    this.child(
                                        Button::new("installed-sort-btn")
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .icon(Icon::new(YeziIcon::ArrowUpDown).size(px(12.0)))
                                            .label(match self.sort_order {
                                                InstalledSortOrder::Recent => {
                                                    t(locale, "installed.sort_recent")
                                                }
                                                InstalledSortOrder::Name => {
                                                    t(locale, "installed.sort_name")
                                                }
                                            })
                                            .tooltip(t(locale, "installed.sort_tooltip"))
                                            .on_click(move |_, _, cx| {
                                                let _ = view_weak_sort.update(cx, |v, cx| {
                                                    v.sort_order = v.sort_order.toggle();
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                }),
                        ),
                )
            })
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{size, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use std::collections::BTreeSet;
    use yezi_core::events::{CoreEvent, UpdateCheckProgress};
    use yezi_core::models::{DownloadProgressPayload, InstalledApp, VersionSource};

    fn sample_installed(id: &str, name: &str) -> InstalledApp {
        InstalledApp {
            app_id: id.to_string(),
            app_name: name.to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Manual,
            installed_at: 1000,
            install_method: "portable_zip".to_string(),
            install_path: format!("C:\\Apps\\{name}.exe"),
            asset_name: format!("{name}.zip"),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        }
    }

    #[gpui::test]
    fn installed_view_platform_empty_focus_updates_and_core_events(cx: &mut TestAppContext) {
        let (store, view, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.navigate_with_focus(ViewType::Installed, Some(ViewFocus::Updates), cx);
                s.library
                    .set_installed_apps(vec![sample_installed("acme/tool", "Tool")]);
                cx.notify();
            });
            let mut slot = None;
            let st_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let v = cx.new(|cx| InstalledView::new(st_win, window, cx));
                    slot = Some(v.clone());
                    cx.new(|cx| Root::new(v, window, cx))
                })
                .unwrap();
            (store, slot.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.0), px(800.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // ViewFocus::Updates routes to Updatable tab and consumes the focus flag.
        cx.read(|cx| {
            assert_eq!(view.read(cx).active_tab(), InstalledFilterTabId::Updatable);
            assert_eq!(store.read(cx).navigation.view_focus, None);
        });

        // Re-entering with ViewFocus::Updates clears both the query and the search InputState.
        vcx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.set_active_tab(InstalledFilterTabId::All, cx);
                v.set_search_query_for_test("tool", window, cx);
            });
        });
        store.update(&mut vcx, |s, cx| {
            s.navigate_with_focus(ViewType::Installed, Some(ViewFocus::Updates), cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.active_tab(), InstalledFilterTabId::Updatable);
            assert!(v.search_query.is_empty());
            assert!(v.search_input.read(cx).value().is_empty());
        });

        // Leaving the view resets the local report cache so re-entry reports again.
        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Home, cx));
        cx.read(|cx| assert!(view.read(cx).last_reported_counts.is_none()));
        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Installed, cx));
        cx.read(|cx| {
            assert!(view.read(cx).last_reported_counts.is_some());
            assert!(store
                .read(cx)
                .platform_filter
                .view_platform_counts
                .is_some());
        });

        // CoreEvent::DownloadProgress and UpdateCheckProgress update store and render cleanly.
        store.update(&mut vcx, |s, cx| {
            s.handle_core_event(
                &CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
                    checked: 1,
                    total: 2,
                    app_id: "acme/tool".to_string(),
                    app_name: "Tool".to_string(),
                }),
                cx,
            );
            s.handle_core_event(
                &CoreEvent::DownloadProgress(DownloadProgressPayload {
                    task_id: "acme/tool".to_string(),
                    downloaded_bytes: 512,
                    total_bytes: 1024,
                    speed_bytes_per_sec: 1024 * 1024,
                    state: yezi_core::models::DownloadState::Downloading,
                    message: None,
                    file_name: Some("tool.zip".to_string()),
                }),
                cx,
            );
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            let s = store.read(cx);
            assert!(s.library.is_checking_updates);
            assert_eq!(
                s.library.update_check_progress.as_ref().map(|p| p.checked),
                Some(1)
            );
            assert_eq!(s.downloads.tasks().len(), 1);
            assert_eq!(s.downloads.tasks()[0].downloaded_bytes, 512);
        });

        // Empty selected_platforms retains header + filter bar and renders FilterEmptyState cleanly.
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(BTreeSet::new(), cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            assert!(store.read(cx).filtered_installed_apps().is_empty());
            assert_eq!(store.read(cx).library.installed_apps.len(), 1);
        });
    }
}
