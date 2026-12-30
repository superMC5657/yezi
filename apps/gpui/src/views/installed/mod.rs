//! 我的应用视图（`InstalledView`）：合并展示已安装应用与可用更新（ADR-0022）、
//! 实时联动筛选签（`全部 / 更新 / 锁定 / 已隐藏 / 下载`）、流式更新检查横幅、
//! 在途下载任务管理、行内版本编辑/探测、更新日志抽屉与批量更新。

pub mod changelog_drawer;
pub mod check_progress_banner;
pub mod download_task_row;
pub mod inline_version_editor;
pub mod installed_row;
pub mod manage_model;
mod update_all;

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::settings_row::field_surface;
use crate::components::{
    bare_input, loading_button_icon, ActionButton, CopyMark, CountLabel, EmptyState,
    FilterEmptyState, FlyoutMenu, FlyoutMenuItem, FocusScroll, PageHeader, RevealOnFocus as _,
};
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, OpenModal, PlatformCounts, ViewFocus, ViewType};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use check_progress_banner::render_check_progress_banner;
use download_task_row::render_download_task_row;
use gpui::Focusable as _;
use gpui::{
    div, prelude::FluentBuilder as _, px, Anchor, AnyElement, AppContext as _, AsyncApp, Context,
    Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use inline_version_editor::InlineVersionEditor;
use installed_row::{
    render_installed_row, ConfirmActionKind, InstalledRowCallbacks, InstalledRowProps,
};
use manage_model::{
    build_rules_map, build_updates_map, compute_installed_stats, filter_and_sort_download_tasks,
    filter_and_sort_installed_apps, matches_installed_search, select_updatable_installed,
    InstalledFilterTabId, InstalledRuleStats, InstalledSortOrder,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use update_all::update_all_button;
use yezi_core::forge::canonical_lookup_id;
#[cfg(test)]
use yezi_core::models::UpdateItem;
use yezi_core::models::{InstalledApp, SharedUpdateItem, UpdateRule};

use crate::components::markdown_view::MarkdownDocument;
use crate::views::plugins::TextCommands;
use crate::views::viewport::Viewport;

// 结构通知使快照失效。定向进度只改变任务的实时值，不改变已装排序。
struct ManageRows {
    revision: u64,
    tab: InstalledFilterTabId,
    query: String,
    sort: InstalledSortOrder,
    rules: HashMap<String, UpdateRule>,
    updates: HashMap<String, SharedUpdateItem>,
    stats: InstalledRuleStats,
    visible: Vec<InstalledApp>,
    share: Rc<Vec<String>>,
    targets: Rc<Vec<SharedUpdateItem>>,
    empty: bool,
}

struct DownloadRows {
    revision: u64,
    query: String,
    ids: Rc<Vec<String>>,
    finished: bool,
}

/// 以内容区实测宽度决定信息密度，侧栏展开和字号变化都可能挤压操作区。
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct ManageLayout {
    compact_search: bool,
    compact_meta: bool,
    compact_header: bool,
}

impl ManageLayout {
    fn for_width(width: gpui::Pixels, theme: &YeziTheme) -> Self {
        Self {
            compact_search: width <= theme.control(720.),
            compact_meta: width <= theme.control(640.),
            compact_header: width <= theme.control(560.),
        }
    }
}

/// 「我的应用」视图组件。
pub struct InstalledView {
    app_store: Entity<AppStore>,
    layout_revision: u64,
    layout: ManageLayout,
    tabs_scroll: ScrollHandle,
    rows: Option<Rc<ManageRows>>,
    downloads: Option<DownloadRows>,
    offscreen_dirty: bool,
    changelog: Option<(String, MarkdownDocument)>,
    active_tab: InstalledFilterTabId,
    search_query: String,
    search_input: Entity<InputState>,
    sort_order: InstalledSortOrder,
    expanded_changelog_id: Option<String>,
    pending_confirm: Option<(ConfirmActionKind, String)>,
    confirm_timer: Option<Task<()>>,
    copied: CopyMark<String>,
    active_editor: Option<Entity<InlineVersionEditor>>,
    /// 展开的更新日志所用的插件命令。同一时刻只展开一份。
    commands: Entity<TextCommands>,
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
            if this.app_store.read(cx).current_view() != ViewType::Installed {
                this.offscreen_dirty = true;
                // The store clears sidebar counts when navigating away.
                this.last_reported_counts = None;
                return;
            }
            this.invalidate_rows();
            this.consume_updates_focus_if_pending(window, cx);
            this.report_counts_if_needed(cx);
            cx.notify();
        });

        let commands = cx.new(|cx| {
            TextCommands::new(app_store.clone(), cx).max_height(changelog_drawer::MAX_HEIGHT)
        });
        // 命令条与结果改变行高，列表需要重新测量。
        let sub_commands = cx.observe(&commands, |this, _, cx| {
            this.layout_revision = this.layout_revision.wrapping_add(1);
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
            layout_revision: 0,
            layout: ManageLayout::default(),
            tabs_scroll: ScrollHandle::new(),
            rows: None,
            downloads: None,
            offscreen_dirty: false,
            changelog: None,
            active_tab: InstalledFilterTabId::All,
            search_query: String::new(),
            search_input,
            sort_order: InstalledSortOrder::Recent,
            expanded_changelog_id: None,
            pending_confirm: None,
            confirm_timer: None,
            copied: CopyMark::default(),
            active_editor: None,
            commands,
            last_reported_counts: None,
            _subscriptions: vec![sub_input, sub_store, sub_commands],
        };
        view.consume_updates_focus_if_pending(window, cx);
        view.report_counts_if_needed(cx);
        view
    }

    #[cfg(test)]
    pub(crate) fn visible_id(&self, index: usize) -> &str {
        &self.rows.as_ref().unwrap().visible[index].app_id
    }

    #[cfg(test)]
    pub(crate) fn toggle_sort(&mut self, cx: &mut Context<Self>) {
        self.sort_order = self.sort_order.toggle();
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn editor(&self) -> Option<Entity<InlineVersionEditor>> {
        self.active_editor.clone()
    }

    #[cfg(test)]
    pub(crate) fn confirm_for_test(&mut self, id: &str, cx: &mut Context<Self>) {
        self.trigger_confirm(ConfirmActionKind::Unmanage, id, cx);
    }

    #[cfg(test)]
    pub(crate) fn confirming(&self) -> Option<&str> {
        self.pending_confirm.as_ref().map(|(_, id)| id.as_str())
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

    /// 设置本地搜索词并同步搜索框文本。
    pub fn set_search_query(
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

    fn invalidate_rows(&mut self) {
        self.offscreen_dirty = false;
        self.rows = None;
        self.downloads = None;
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
        let counts =
            store.installed_platform_counts(self.active_tab == InstalledFilterTabId::Hidden);
        if self.last_reported_counts != Some(counts) {
            self.last_reported_counts = Some(counts);
            self.app_store.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Installed, Some(counts), cx);
            });
        }
    }

    fn trigger_confirm(&mut self, kind: ConfirmActionKind, app_id: &str, cx: &mut Context<Self>) {
        if kind == ConfirmActionKind::Uninstall {
            self.cancel_confirm(cx);
            self.app_store
                .update(cx, |store, cx| store.uninstall_app(app_id, cx));
            return;
        }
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
                        crate::frame_trace::count("submit.version");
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

    fn build_row_callbacks(&self, cx: &Context<Self>) -> InstalledRowCallbacks {
        InstalledRowCallbacks {
            on_start_edit_version: {
                let w = cx.weak_entity();
                Rc::new(move |id, ver, window, cx| {
                    let _ = w.update(cx, |v, cx| v.start_edit_version(id, ver, window, cx));
                })
            },
            on_copy_path: {
                let w = cx.weak_entity();
                Rc::new(move |id, path, cx| {
                    let _ = w.update(cx, |v, cx| {
                        CopyMark::copy(v, |v| &mut v.copied, id.into(), path.into(), cx);
                    });
                })
            },
            on_toggle_changelog: {
                let w = cx.weak_entity();
                Rc::new(move |id, cx| {
                    let _ = w.update(cx, |v, cx| {
                        v.layout_revision = v.layout_revision.wrapping_add(1);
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
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_header(
        &self,
        rules_count: usize,
        share_ids: Rc<Vec<String>>,
        updatable_targets: Rc<Vec<SharedUpdateItem>>,
        has_updates: bool,
        is_checking: bool,
        is_updating_all: bool,
        locale: Locale,
    ) -> AnyElement {
        let mut actions = h_flex().flex_shrink_0().items_center().gap(px(6.0));
        if has_updates {
            actions = actions
                .child(update_all_button(
                    &self.app_store,
                    updatable_targets,
                    is_checking,
                    is_updating_all,
                    locale,
                ))
                .child(self.render_check_updates_icon_button(is_checking, is_updating_all, locale));
        } else {
            actions = actions.child(self.render_check_updates_primary_button(
                is_checking,
                is_updating_all,
                locale,
            ));
        }
        actions = actions.child(self.render_header_overflow_menu(rules_count, share_ids, locale));

        PageHeader::new(t(locale, "installed.title_label"))
            .actions(actions)
            .into_any_element()
    }

    fn render_header_overflow_menu(
        &self,
        rules_count: usize,
        share_ids: Rc<Vec<String>>,
        locale: Locale,
    ) -> AnyElement {
        let store_scan = self.app_store.clone();
        let store_rules = self.app_store.clone();
        let mut items = vec![
            FlyoutMenuItem::action(t(locale, "installed.scan_local_apps"), move |_, _, cx| {
                store_scan.update(cx, |s, cx| {
                    s.open_modal(OpenModal::AppImport, cx);
                });
            })
            .icon(YeziIcon::ScanLine),
            FlyoutMenuItem::action(t(locale, "installed.rules"), move |_, _, cx| {
                store_rules.update(cx, |s, cx| {
                    s.open_modal(OpenModal::RulesManager, cx);
                });
            })
            .icon(YeziIcon::Shield)
            .count(rules_count),
        ];
        if !share_ids.is_empty() {
            let store_share = self.app_store.clone();
            items.push(
                FlyoutMenuItem::action(t(locale, "installed.share_collection"), move |_, _, cx| {
                    store_share.update(cx, |s, cx| {
                        s.open_modal(
                            OpenModal::CollectionShare {
                                app_ids: share_ids.as_ref().clone(),
                            },
                            cx,
                        );
                    });
                })
                .icon(YeziIcon::Share2),
            );
        }

        FlyoutMenu::new(
            Button::new("installed-header-more-btn")
                .ghost()
                .xsmall()
                .size_7()
                .icon(Icon::new(YeziIcon::MoreHorizontal).size(px(14.0)))
                .tooltip(t(locale, "installed.header_more_options")),
        )
        .anchor(Anchor::TopRight)
        .min_width(px(196.0))
        .items(items)
        .into_any_element()
    }

    fn render_check_updates_primary_button(
        &self,
        is_checking: bool,
        is_updating_all: bool,
        locale: Locale,
    ) -> AnyElement {
        let store = self.app_store.clone();
        Button::new("installed-check-updates-btn")
            .primary()
            .xsmall()
            .h_7()
            .px(px(10.0))
            .disabled(is_checking || is_updating_all)
            .map(|button| {
                if is_checking {
                    button.icon(loading_button_icon(px(13.0)))
                } else {
                    button.icon(Icon::new(YeziIcon::RotateCcw).size(px(13.0)))
                }
            })
            .when(!self.layout.compact_header, |button| {
                button.label(if is_checking {
                    t(locale, "installed.checking")
                } else {
                    t(locale, "installed.check_updates")
                })
            })
            .tooltip(t(locale, "installed.check_tooltip"))
            .on_click(move |_, _, cx| {
                store.update(cx, |s, cx| {
                    s.check_for_updates_and_refresh(cx);
                });
            })
            .into_any_element()
    }

    fn render_check_updates_icon_button(
        &self,
        is_checking: bool,
        is_updating_all: bool,
        locale: Locale,
    ) -> AnyElement {
        let store = self.app_store.clone();
        Button::new("installed-check-updates-btn")
            .ghost()
            .xsmall()
            .size_7()
            .disabled(is_checking || is_updating_all)
            .map(|button| {
                if is_checking {
                    button.icon(loading_button_icon(px(14.0)))
                } else {
                    button.icon(Icon::new(YeziIcon::RotateCcw).size(px(14.0)))
                }
            })
            .tooltip(t(locale, "installed.check_tooltip"))
            .on_click(move |_, _, cx| {
                store.update(cx, |s, cx| {
                    s.check_for_updates_and_refresh(cx);
                });
            })
            .into_any_element()
    }

    fn render_filter_bar(
        &self,
        stats: &InstalledRuleStats,
        visible_downloads_len: usize,
        has_finished_downloads: bool,
        theme: &YeziTheme,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = Locale::current(cx);
        let palette = &theme.palette;
        let tab_specs = [
            (
                InstalledFilterTabId::All,
                t(locale, "installed.filter_all"),
                stats.all_count,
            ),
            (
                InstalledFilterTabId::Updatable,
                t(locale, "installed.filter_updatable"),
                stats.updatable_count,
            ),
            (
                InstalledFilterTabId::Frozen,
                t(locale, "installed.filter_frozen"),
                stats.frozen_count,
            ),
            (
                InstalledFilterTabId::Hidden,
                t(locale, "installed.hidden"),
                stats.hidden_count,
            ),
            (
                InstalledFilterTabId::Downloads,
                t(locale, "installed.filter_downloads"),
                visible_downloads_len,
            ),
        ];

        let mut tabs_row = h_flex()
            .id("installed-filter-tabs")
            .debug_selector(|| "installed-filter-tabs".into())
            .min_w_0()
            .overflow_x_scroll()
            .track_scroll(&self.tabs_scroll)
            .map(|area| FocusScroll::new(&self.tabs_scroll).horizontal(area, px(16.0)))
            .items_center()
            .gap(px(2.0));
        for (tab_id, label, count) in tab_specs {
            let active = self.active_tab == tab_id;
            let view_weak = cx.weak_entity();
            tabs_row = tabs_row.child(
                h_flex()
                    .id(SharedString::from(format!(
                        "installed-filter-tab-{}",
                        tab_id.key()
                    )))
                    .debug_selector(|| format!("installed-filter-tab-{}", tab_id.key()))
                    .card_focus(palette.focus_ring, label)
                    .role(gpui::Role::Tab)
                    .aria_selected(active)
                    .relative()
                    .flex_shrink_0()
                    .h(theme.space(28.0))
                    .px(px(8.0))
                    .gap(px(6.0))
                    .items_center()
                    .rounded(theme.radii.xs)
                    .text_size(px(12.5))
                    // 选中只换颜色，字重不变，切换时标签宽度不会跳动
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .cursor_pointer()
                    .text_color(if active {
                        palette.text_primary
                    } else {
                        palette.text_tertiary
                    })
                    // 选中时也要带悬停样式：没有它 GPUI 不更新悬停状态，切走后文字会一直亮着
                    .hover(|h| {
                        let h = h.text_color(palette.text_primary);
                        if active {
                            h
                        } else {
                            h.bg(palette.bg_hover)
                        }
                    })
                    .on_click(move |_, _, cx| {
                        let _ = view_weak.update(cx, |v, cx| {
                            v.set_active_tab(tab_id, cx);
                        });
                    })
                    .child(CountLabel::new(label, count).active(active))
                    .when(active, |s| {
                        s.child(
                            div()
                                .absolute()
                                .left(px(10.0))
                                .right(px(10.0))
                                .bottom_0()
                                .h(px(2.0))
                                .rounded(px(1.0))
                                .bg(palette.text_primary),
                        )
                    })
                    .reveal_on_focus(),
            );
        }

        let mut right_controls = h_flex().flex_shrink_0().items_center().gap(px(6.0));
        if self.active_tab == InstalledFilterTabId::Downloads && has_finished_downloads {
            right_controls = right_controls.child(self.clear_downloads_button(locale));
        }
        if self.active_tab != InstalledFilterTabId::Downloads {
            right_controls = right_controls.child(self.sort_button(locale, cx));
        }

        let clear_tip: SharedString = t(locale, "installed.clear_search").into();
        let view_weak_clear = cx.weak_entity();
        let search_focused = self
            .search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let search_box = field_surface(search_focused, theme)
            .debug_selector(|| "installed-search-box".into())
            .w(px(if self.layout.compact_header {
                132.
            } else if self.layout.compact_search {
                168.
            } else {
                220.
            }))
            .h(theme.space(28.0))
            .px(px(7.0))
            .gap(px(6.0))
            .items_center()
            .child(
                Icon::new(YeziIcon::Search)
                    .size(px(13.0))
                    .text_color(if search_focused {
                        palette.text_primary
                    } else {
                        palette.text_tertiary
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(bare_input(&self.search_input, theme)),
            )
            .when(!self.search_query.is_empty(), |this| {
                this.child(
                    div()
                        .id("installed-search-clear")
                        .debug_selector(|| "installed-search-clear".into())
                        .card_focus(palette.focus_ring, t(locale, "installed.clear_search"))
                        .w(px(18.0))
                        .h(px(18.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme.radii.xs)
                        .text_color(palette.text_tertiary)
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
                        .tooltip(move |window, cx| {
                            Tooltip::new(clear_tip.clone()).build(window, cx)
                        })
                        .on_click(move |_, window, cx| {
                            let _ = view_weak_clear.update(cx, |v, cx| {
                                v.set_search_query("", window, cx);
                                window.focus(&v.search_input.read(cx).focus_handle(cx), cx);
                            });
                        })
                        .child(Icon::new(YeziIcon::X).size(px(12.0))),
                )
            });

        right_controls = right_controls.child(search_box);

        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(tabs_row)
            .child(right_controls)
            .into_any_element()
    }

    fn clear_downloads_button(&self, locale: Locale) -> ActionButton {
        let store = self.app_store.clone();
        ActionButton::new(
            "installed-dl-clear-finished",
            t(locale, "installed.downloads_clear_finished"),
        )
        .on_click(move |_, _, cx| {
            store.update(cx, |s, cx| {
                s.clear_finished_downloads(cx);
            });
        })
    }

    fn sort_button(&self, locale: Locale, cx: &Context<Self>) -> ActionButton {
        let view_weak = cx.weak_entity();
        let current = t(
            locale,
            match self.sort_order {
                InstalledSortOrder::Recent => "installed.sort_recent",
                InstalledSortOrder::Name => "installed.sort_name",
            },
        );
        ActionButton::icon_only("installed-sort-btn", YeziIcon::ArrowUpDown, current)
            .tooltip(format!(
                "{} · {current}",
                t(locale, "installed.sort_tooltip")
            ))
            .on_click(move |_, _, cx| {
                let _ = view_weak.update(cx, |v, cx| {
                    v.sort_order = v.sort_order.toggle();
                    cx.notify();
                });
            })
    }

    fn render_downloads_body(
        &self,
        download_tasks_empty: bool,
        visible_downloads: Rc<Vec<String>>,
        locale: Locale,
        theme: &YeziTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        if visible_downloads.is_empty() {
            if download_tasks_empty {
                return EmptyState::new()
                    .title(t(locale, "installed.downloads_empty_title"))
                    .icon(YeziIcon::DownloadCloud)
                    .description(t(locale, "installed.downloads_empty_desc"))
                    .into_any_element();
            }
            let view_weak = cx.weak_entity();
            return EmptyState::new()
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
                            let _ = view_weak.update(cx, |v, cx| {
                                v.set_search_query("", window, cx);
                            });
                        }),
                )
                .into_any_element();
        }

        let ids = visible_downloads.clone();
        let store = self.app_store.clone();
        Viewport::new(
            "downloads-rows",
            ids.len(),
            theme.control(62.),
            move |ix, _, window, cx| {
                let store_ref = store.read(cx);
                let id = &ids[ix];
                store_ref.track_task(id, window);
                let Some(task) = store_ref.downloads.get(id) else {
                    return div().into_any_element();
                };
                let icon = store_ref
                    .catalog
                    .merged_by_key(id)
                    .map(|s| s.core.icon.as_str());
                render_download_task_row(task, icon, store.clone(), locale, YeziTheme::global(cx))
            },
        )
        .keyed(move |ix| visible_downloads[ix].clone())
        .into_any_element()
    }

    fn render_load_failed_body(&self, err_text: String, locale: Locale) -> AnyElement {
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
    }

    fn render_platform_empty_body(&self, locale: Locale) -> AnyElement {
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
    }

    fn render_no_installed_body(&self, locale: Locale) -> AnyElement {
        let store_scan = self.app_store.clone();
        let scan_btn = Button::new("installed-empty-scan")
            .secondary()
            .small()
            .icon(Icon::new(YeziIcon::ScanLine).size(px(14.0)))
            .label(t(locale, "installed.scan_local_apps"))
            .on_click(move |_, _, cx| {
                store_scan.update(cx, |s, cx| {
                    s.open_modal(OpenModal::AppImport, cx);
                });
            });
        EmptyState::new()
            .title(t(locale, "installed.empty_title"))
            .icon(YeziIcon::FolderOpen)
            .description(t(locale, "installed.empty_desc"))
            .action(scan_btn)
            .into_any_element()
    }

    fn render_no_match_body(&self, locale: Locale, cx: &Context<Self>) -> AnyElement {
        let view_weak = cx.weak_entity();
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
                        let _ = view_weak.update(cx, |v, cx| {
                            v.active_tab = InstalledFilterTabId::All;
                            v.set_search_query("", window, cx);
                        });
                    }),
            )
            .into_any_element()
    }

    fn render_installed_list(
        &self,
        rows: Rc<ManageRows>,
        locale: Locale,
        theme: &YeziTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let store = self.app_store.clone();
        let editor = self.active_editor.clone();
        let commands = self.commands.clone();
        let copied = self.copied.current().cloned();
        let confirm = self.pending_confirm.clone();
        let changelog = self.changelog.as_ref().map(|(_, doc)| doc.clone());
        let expanded = self.expanded_changelog_id.clone();
        let keys = rows.clone();
        let row_callbacks = self.build_row_callbacks(cx);
        let layout = self.layout;
        Viewport::new(
            "installed-rows",
            rows.visible.len(),
            theme.control(53.),
            move |ix, _, _, cx| {
                let app = &rows.visible[ix];
                let key = canonical_lookup_id(&app.app_id);
                let rule = rows.rules.get(&key);
                let update = rows.updates.get(&key).map(Arc::as_ref);
                let pending_confirm = confirm
                    .as_ref()
                    .filter(|(_, id)| id == &app.app_id)
                    .map(|(k, _)| *k);
                let s = store.read(cx);
                let library = &s.library;
                render_installed_row(
                    InstalledRowProps {
                        app,
                        compact_meta: layout.compact_meta,
                        catalog: &s.catalog,
                        rule,
                        update,
                        changelog: changelog
                            .as_ref()
                            .filter(|_| expanded.as_deref() == Some(&app.app_id)),
                        is_copied: copied.as_deref() == Some(&app.app_id),
                        is_updating_row: library.installing_app_ids.contains(&key)
                            || s.downloads
                                .get(&key)
                                .is_some_and(|task| task.status.is_active()),
                        is_uninstalling: library.uninstalling_app_ids.contains(&key),
                        is_checking_or_updating_all: library.is_checking_updates
                            || library.is_updating_all,
                        pending_confirm,
                        active_editor: editor.as_ref(),
                        commands: &commands,
                    },
                    row_callbacks.clone(),
                    store.clone(),
                    locale,
                    YeziTheme::global(cx),
                    cx,
                )
            },
        )
        .revision(self.layout_revision)
        .keyed(move |ix| keys.visible[ix].app_id.clone())
        .into_any_element()
    }
}

impl Render for InstalledView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frame_trace::count("render.installed");
        if self.offscreen_dirty {
            self.invalidate_rows();
        }
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);

        let store = self.app_store.read(cx);
        for resource in [
            crate::stores::Resource::DownloadList,
            crate::stores::Resource::UpdateCheck,
            crate::stores::Resource::Updates,
        ] {
            store.track(resource, window);
        }
        let library = &store.library;
        let catalog = &store.catalog;
        let download_tasks = store.downloads.tasks();
        let is_checking = library.is_checking_updates;
        let is_updating_all = library.is_updating_all;
        let rebuild = self.rows.as_ref().is_none_or(|r| {
            r.tab != self.active_tab
                || r.query != self.search_query
                || r.sort != self.sort_order
                || r.revision != store.updates_revision
        });
        if rebuild {
            self.layout_revision = self.layout_revision.wrapping_add(1);
            crate::frame_trace::count("derive.manage");
            let filtered_installed = store.filtered_installed_apps();
            let rules_by_id = build_rules_map(&library.update_rules);
            let updates_by_id = build_updates_map(&store.filtered_updates());
            let search_matched_apps: Vec<_> = filtered_installed
                .iter()
                .filter(|a| matches_installed_search(a, catalog, &self.search_query))
                .cloned()
                .collect();
            let stats = compute_installed_stats(&search_matched_apps, &rules_by_id, &updates_by_id);
            let updatable_targets =
                select_updatable_installed(&filtered_installed, &rules_by_id, &updates_by_id);
            let visible_apps = filter_and_sort_installed_apps(
                &filtered_installed,
                catalog,
                &rules_by_id,
                &updates_by_id,
                self.active_tab,
                &self.search_query,
                self.sort_order,
            );

            let share_ids: Vec<String> = filtered_installed
                .iter()
                .filter(|a| {
                    !rules_by_id
                        .get(&canonical_lookup_id(&a.app_id))
                        .is_some_and(|r| r.is_hidden)
                })
                .map(|a| a.app_id.clone())
                .collect();

            self.rows = Some(Rc::new(ManageRows {
                revision: store.updates_revision,
                tab: self.active_tab,
                query: self.search_query.clone(),
                sort: self.sort_order,
                rules: rules_by_id,
                updates: updates_by_id,
                stats,
                visible: visible_apps,
                targets: Rc::new(updatable_targets),
                share: Rc::new(share_ids),
                empty: filtered_installed.is_empty(),
            }));
        }
        let rows = self.rows.as_ref().unwrap();
        let visible_apps = &rows.visible;
        if self
            .downloads
            .as_ref()
            .is_none_or(|r| r.revision != store.downloads_revision || r.query != self.search_query)
        {
            self.downloads = Some(DownloadRows {
                revision: store.downloads_revision,
                query: self.search_query.clone(),
                ids: Rc::new(filter_and_sort_download_tasks(
                    download_tasks,
                    &self.search_query,
                )),
                finished: download_tasks
                    .iter()
                    .any(|t| t.visible_in_downloads() && t.status.is_terminal()),
            });
        }
        let downloads = self.downloads.as_ref().unwrap();
        let is_platform_filtered_empty =
            rows.empty && (!library.installed_apps.is_empty() || store.platform_filter.is_empty());
        let downloads_empty = !download_tasks.iter().any(|t| t.visible_in_downloads());
        let show_filter_bar = !rows.empty || is_platform_filtered_empty || !downloads_empty;
        let log = self
            .expanded_changelog_id
            .as_ref()
            .and_then(|id| rows.updates.get(&canonical_lookup_id(id)));
        match log {
            Some(u)
                if self.changelog.as_ref().is_none_or(|(id, doc)| {
                    id != &u.app_id || (rebuild && !doc.matches(&u.changelog))
                }) =>
            {
                self.changelog = Some((u.app_id.clone(), u.changelog.clone().into()));
            }
            None => self.changelog = None,
            _ => {}
        }
        let source = log
            .zip(self.changelog.as_ref())
            .filter(|(_, (_, text))| !text.is_empty())
            .map(|(update, (_, text))| changelog_drawer::text_source(update, text.clone()));
        let header = self.render_header(
            library.update_rules.len(),
            rows.share.clone(),
            rows.targets.clone(),
            !rows.targets.is_empty(),
            is_checking,
            is_updating_all,
            locale,
        );
        let progress_banner = is_checking.then(|| {
            render_check_progress_banner(library.update_check_progress.as_ref(), locale, theme)
        });
        let filter_bar = show_filter_bar.then(|| {
            self.render_filter_bar(
                &rows.stats,
                downloads.ids.len(),
                downloads.finished,
                theme,
                window,
                cx,
            )
        });

        let stale_error = library
            .install_load_error
            .clone()
            .filter(|_| !rows.empty && self.active_tab != InstalledFilterTabId::Downloads);
        let body: AnyElement = if self.active_tab == InstalledFilterTabId::Downloads {
            self.render_downloads_body(downloads_empty, downloads.ids.clone(), locale, theme, cx)
        } else if rows.empty && library.install_load_error.is_some() {
            self.render_load_failed_body(
                library.install_load_error.clone().unwrap_or_default(),
                locale,
            )
        } else if is_platform_filtered_empty {
            self.render_platform_empty_body(locale)
        } else if rows.empty {
            self.render_no_installed_body(locale)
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
                    .success_icon(true)
                    .into_any_element()
            }
        } else if visible_apps.is_empty() {
            self.render_no_match_body(locale, cx)
        } else {
            self.render_installed_list(rows.clone(), locale, theme, cx)
        };

        self.commands
            .update(cx, |commands, cx| commands.show(source, cx));

        let view = cx.weak_entity();
        let layout = self.layout;
        v_flex()
            .on_children_prepainted(move |children, _, cx| {
                let Some(header) = children.first() else {
                    return;
                };
                let next = ManageLayout::for_width(header.size.width, YeziTheme::global(cx));
                if layout != next {
                    let view = view.clone();
                    cx.defer(move |cx| {
                        let _ = view.update(cx, |v, cx| {
                            v.layout = next;
                            cx.notify();
                        });
                    });
                }
            })
            .id("installed-view-root")
            .w_full()
            .pb(px(24.0))
            .child(header)
            .child(
                v_flex()
                    .w_full()
                    .gap(px(12.0))
                    .when_some(progress_banner, |this, banner| this.child(banner))
                    .when_some(filter_bar, |this, bar| this.child(bar))
                    .when_some(stale_error, |this, error| {
                        let store = self.app_store.clone();
                        this.child(
                            h_flex()
                                .gap_2()
                                .child(crate::components::InlineNotice::new(
                                    crate::theme::NoticeTone::Warning,
                                    crate::i18n::t_args(
                                        locale,
                                        "installed.stale_inventory",
                                        &[("error", &error)],
                                    ),
                                ))
                                .child(
                                    Button::new("installed-retry-stale")
                                        .small()
                                        .secondary()
                                        .label(t(locale, "installed.retry_load"))
                                        .on_click(move |_, _, cx| {
                                            store.update(cx, |s, cx| s.refresh_installed_apps(cx))
                                        }),
                                ),
                        )
                    })
                    .child(body),
            )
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

    pub(super) fn sample_installed(id: &str, name: &str) -> InstalledApp {
        InstalledApp {
            app_id: id.to_string(),
            app_name: name.to_string(),
            version: "1.0.0".to_string(),
            version_source: VersionSource::Manual,
            installed_at: 1000,
            install_method: "portable_zip".to_string(),
            install_scope: None,
            install_path: format!("C:\\Apps\\{name}.exe"),
            asset_name: format!("{name}.zip"),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        }
    }

    #[gpui::test]
    fn deb_installed_row_keeps_package_version_when_release_build_changes(cx: &mut TestAppContext) {
        let id = "acme/review-ide";
        let mut app = sample_installed(id, "Review IDE");
        app.version = "1.5.0".into();
        // Reconciled dpkg rows have an authoritative, non-editable auto version.
        app.version_source = VersionSource::Auto;
        app.install_path = "/usr/bin/review-ide".into();
        app.install_method = "deb".into();
        app.asset_name = "review-ide_2.0.0_all.deb".into();
        let (store, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.navigate(ViewType::Installed, cx);
                    s.library.set_installed_apps(vec![app.clone()]);
                    cx.notify();
                });
                let view = cx.new(|cx| InstalledView::new(store.clone(), window, cx));
                (store, Root::new(view, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.), px(800.)));
        let draw = |vcx: &mut VisualTestContext| {
            // The first pass measures the viewport; the second includes its row.
            for _ in 0..2 {
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
        };
        draw(&mut vcx);
        assert!(vcx.debug_bounds("installed-acme/review-ide").is_some());
        assert!(vcx.debug_bounds("installed-version-false-1.5.0").is_some());
        assert!(vcx.debug_bounds("row-log-acme/review-ide").is_none());

        let wire: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/deb_rebuild_update.json"
        ))
        .unwrap();
        let item = UpdateItem {
            release_target: None,
            app_id: wire["app_id"].as_str().unwrap().into(),
            app_name: app.app_name,
            current_version: wire["current_version"].as_str().unwrap().into(),
            latest_version: wire["latest_version"].as_str().unwrap().into(),
            changelog: "Same tag, verified new archive".into(),
            icon: None,
            icon_bg: None,
        };
        // A retired check for an installation whose *local* version was 2.0.0
        // cannot update this 1.5.0 row. Do not weaken that stale-event guard.
        let mut stale = item.clone();
        stale.current_version.clone_from(&item.latest_version);
        store.update(&mut vcx, |s, cx| {
            s.handle_core_event(&CoreEvent::UpdateItemFound(std::sync::Arc::new(stale)), cx)
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("installed-version-true-2.0.0").is_none());
        assert!(vcx.debug_bounds("row-log-acme/review-ide").is_none());
        store.update(&mut vcx, |s, cx| {
            s.handle_core_event(&CoreEvent::UpdateItemFound(std::sync::Arc::new(item)), cx)
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("installed-version-false-1.5.0").is_some());
        assert!(vcx.debug_bounds("installed-version-true-2.0.0").is_some());
        assert!(vcx.debug_bounds("row-log-acme/review-ide").is_some());
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn release_notes_offer_plugin_commands_and_make_room_for_the_result(cx: &mut TestAppContext) {
        let ids = ["acme/one", "acme/two"];
        let ((store, view), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                crate::window::init_components(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.navigate(ViewType::Installed, cx);
                    s.plugins = Some(crate::views::plugins::tests::with_command(
                        yezi_core::services::plugins::Kind::Changelog,
                    ));
                    s.library
                        .set_installed_apps(ids.map(|id| sample_installed(id, id)).into());
                    cx.notify();
                });
                let view = cx.new(|cx| InstalledView::new(store.clone(), window, cx));
                ((store, view.clone()), Root::new(view, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.), px(900.)));
        let draw = |vcx: &mut VisualTestContext| {
            for _ in 0..3 {
                vcx.run_until_parked();
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
        };
        draw(&mut vcx);
        for id in ids {
            let item = UpdateItem {
                release_target: None,
                app_id: id.into(),
                app_name: id.into(),
                current_version: "1.0.0".into(),
                latest_version: "2.0.0".into(),
                changelog: "- Fixed one thing\n".repeat(40),
                icon: None,
                icon_bg: None,
            };
            store.update(&mut vcx, |s, cx| {
                s.handle_core_event(&CoreEvent::UpdateItemFound(Arc::new(item)), cx)
            });
        }
        draw(&mut vcx);
        let expand = |vcx: &mut VisualTestContext, id: &str| {
            view.update(vcx, |v, cx| {
                v.expanded_changelog_id = Some(id.into());
                v.layout_revision += 1;
                cx.notify();
            });
            draw(vcx);
        };
        expand(&mut vcx, "acme/one");
        assert!(vcx.debug_bounds("command-sample.one-echo").is_some());
        let commands = view.read_with(&vcx, |v, _| v.commands.clone());
        let next = |vcx: &mut VisualTestContext| {
            let first = vcx.debug_bounds("installed-acme/one").unwrap().top();
            let second = vcx.debug_bounds("installed-acme/two").unwrap().top();
            (second - first).abs()
        };
        let original = next(&mut vcx);
        assert!(original > px(changelog_drawer::MAX_HEIGHT));
        commands.update(&mut vcx, |c, cx| {
            c.show_result(serde_json::json!({"type":"markdown","content":"short"}), cx)
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("plugin-output-body").is_some());
        // The next row follows the shorter result.
        assert!(next(&mut vcx) < original);
        commands.update(&mut vcx, |c, cx| c.show_original(true, cx));
        draw(&mut vcx);
        assert!(next(&mut vcx) > original);
        // Only one row is open, so its result does not move to the other one.
        expand(&mut vcx, "acme/two");
        assert!(vcx.debug_bounds("plugin-output").is_none());
        assert!(vcx.debug_bounds("command-sample.one-echo").is_some());
    }

    #[gpui::test]
    fn self_managed_rows_say_so_and_offer_no_update_or_uninstall(cx: &mut TestAppContext) {
        let handle = crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.navigate(ViewType::Installed, cx);
                let mut linked = sample_installed("acme/linked", "linked");
                linked.version.clear();
                linked.version_source = VersionSource::Manual;
                linked.install_scope = Some(yezi_core::models::InstallScope::SelfManaged);
                let mut plain = sample_installed("acme/plain", "plain");
                plain.version_source = VersionSource::Auto;
                s.library.set_installed_apps(vec![linked, plain]);
                cx.notify();
            });
            let view = cx.new(|cx| InstalledView::new(store, window, cx));
            ((), Root::new(view, window, cx))
        })
        .1;
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.), px(800.)));
        let draw = |vcx: &mut VisualTestContext| {
            for _ in 0..2 {
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
        };
        draw(&mut vcx);
        assert!(vcx.debug_bounds("row-self-managed-acme/linked").is_some());
        assert!(vcx.debug_bounds("installed-method-acme/linked").is_none());
        assert!(vcx.debug_bounds("row-self-managed-acme/plain").is_none());
        assert!(vcx.debug_bounds("installed-method-acme/plain").is_some());

        // Details, copy path, hide, stop managing; an ordinary row adds tools, lock and uninstall.
        for (row, actions) in [("installed-acme/linked", 4), ("installed-acme/plain", 7)] {
            let bounds = vcx.debug_bounds(row).unwrap();
            let more = gpui::point(bounds.right() - px(20.), bounds.center().y);
            vcx.simulate_click(more, gpui::Modifiers::none());
            draw(&mut vcx);
            let shown = [
                "flyout-item-0",
                "flyout-item-1",
                "flyout-item-2",
                "flyout-item-3",
                "flyout-item-4",
                "flyout-item-5",
                "flyout-item-6",
                "flyout-item-7",
                "flyout-item-8",
                "flyout-item-9",
            ]
            .into_iter()
            .filter(|item| vcx.debug_bounds(item).is_some())
            .count();
            assert_eq!(shown, actions, "{row}");
            vcx.simulate_keystrokes("escape");
            draw(&mut vcx);
        }
    }

    #[gpui::test]
    fn hidden_apps_only_show_in_their_tab_and_locked_rows_carry_a_mark(cx: &mut TestAppContext) {
        let (view, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.navigate(ViewType::Installed, cx);
                    s.library.set_installed_apps(
                        ["plain", "locked", "hidden"]
                            .map(|name| sample_installed(&format!("acme/{name}"), name))
                            .to_vec(),
                    );
                    s.library.update_rules = [("acme/locked", true), ("acme/hidden", false)]
                        .map(|(id, is_frozen)| UpdateRule {
                            app_id: id.into(),
                            skipped_version: None,
                            is_frozen,
                            is_hidden: !is_frozen,
                            updated_at: 0,
                        })
                        .to_vec();
                    cx.notify();
                });
                let view = cx.new(|cx| InstalledView::new(store, window, cx));
                (view.clone(), Root::new(view, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.), px(800.)));
        for (tab, visible) in [
            (InstalledFilterTabId::All, ["plain", "locked"].as_slice()),
            (InstalledFilterTabId::Frozen, &["locked"]),
            (InstalledFilterTabId::Hidden, &["hidden"]),
        ] {
            // 用页面上的标签切换，标签缺失时测试也会失败
            let selector: &'static str = match tab {
                InstalledFilterTabId::All => "installed-filter-tab-all",
                InstalledFilterTabId::Frozen => "installed-filter-tab-frozen",
                _ => "installed-filter-tab-hidden",
            };
            let draw = |vcx: &mut VisualTestContext| {
                for _ in 0..2 {
                    vcx.update(|window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                }
            };
            draw(&mut vcx);
            let center = vcx.debug_bounds(selector).unwrap().center();
            vcx.simulate_click(center, gpui::Modifiers::none());
            draw(&mut vcx);
            assert_eq!(view.read_with(&vcx, |v, _| v.active_tab()), tab);
            for (name, row, mark) in [
                ("plain", "installed-acme/plain", "row-locked-acme/plain"),
                ("locked", "installed-acme/locked", "row-locked-acme/locked"),
                ("hidden", "installed-acme/hidden", "row-locked-acme/hidden"),
            ] {
                let shown = visible.contains(&name);
                assert_eq!(vcx.debug_bounds(row).is_some(), shown, "{selector} {name}");
                assert_eq!(
                    vcx.debug_bounds(mark).is_some(),
                    shown && name == "locked",
                    "{selector} {name}"
                );
            }
        }
    }

    #[gpui::test]
    fn update_all_panel_closes_on_cancel_escape_and_when_a_check_starts(cx: &mut TestAppContext) {
        use crate::components::app_card::press_card_key;
        const TRIGGER: &str = "installed-update-all-btn";
        const PANEL: &str = "installed-update-all-panel";
        let (store, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.navigate(ViewType::Installed, cx);
                    let ids = ["acme/one", "acme/two"];
                    s.library
                        .set_installed_apps(ids.map(|id| sample_installed(id, id)).to_vec());
                    s.library.replace_updates(
                        ids.map(|id| UpdateItem {
                            release_target: None,
                            app_id: id.into(),
                            app_name: id.into(),
                            current_version: "1.0.0".into(),
                            latest_version: "2.0.0".into(),
                            changelog: String::new(),
                            icon: None,
                            icon_bg: None,
                        })
                        .map(Arc::new)
                        .to_vec(),
                    );
                    cx.notify();
                });
                let view = cx.new(|cx| InstalledView::new(store.clone(), window, cx));
                (store, Root::new(view, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1100.), px(800.)));
        let draw = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            for _ in 0..2 {
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
        };
        let click = |vcx: &mut VisualTestContext, selector: &'static str| {
            let center = vcx.debug_bounds(selector).expect(selector).center();
            vcx.simulate_click(center, gpui::Modifiers::none());
            draw(vcx);
        };
        draw(&mut vcx);

        // 清单按内容增高，超过上限后停在整行处滚动
        let list_height = |vcx: &mut VisualTestContext| {
            vcx.debug_bounds("installed-update-all-list")
                .unwrap()
                .size
                .height
        };
        click(&mut vcx, TRIGGER);
        assert!(vcx.debug_bounds(PANEL).is_some());
        let row = list_height(&mut vcx) / 2.0;
        click(&mut vcx, "installed-update-all-cancel");
        let updates = store.update(&mut vcx, |s, cx| {
            let updates = s.library.updates.clone();
            let many = (0..20).map(|ix| UpdateItem {
                release_target: None,
                app_id: format!("acme/{ix}"),
                ..updates[0].as_ref().clone()
            });
            let many: Vec<_> = many.collect();
            s.library.set_installed_apps(
                many.iter()
                    .map(|item| sample_installed(&item.app_id, &item.app_id))
                    .collect(),
            );
            s.library
                .replace_updates(many.into_iter().map(Arc::new).collect());
            cx.notify();
            updates
        });
        draw(&mut vcx);
        click(&mut vcx, TRIGGER);
        assert_eq!(list_height(&mut vcx), row * 7.0);
        click(&mut vcx, "installed-update-all-cancel");
        store.update(&mut vcx, |s, cx| {
            s.library.set_installed_apps(
                ["acme/one", "acme/two"]
                    .map(|id| sample_installed(id, id))
                    .to_vec(),
            );
            s.library.replace_updates(updates);
            cx.notify();
        });
        draw(&mut vcx);

        click(&mut vcx, TRIGGER);
        assert!(vcx.debug_bounds(PANEL).is_some());
        click(&mut vcx, "installed-update-all-cancel");
        assert!(vcx.debug_bounds(PANEL).is_none());
        click(&mut vcx, TRIGGER);
        press_card_key(&mut vcx, "escape");
        draw(&mut vcx);
        assert!(vcx.debug_bounds(PANEL).is_none());

        // 检查更新会改动清单，已打开的面板随之收起，结束后也不会自己弹回来。
        click(&mut vcx, TRIGGER);
        assert!(vcx.debug_bounds(PANEL).is_some());
        for checking in [true, false] {
            store.update(&mut vcx, |s, cx| {
                s.library.is_checking_updates = checking;
                cx.notify();
            });
            draw(&mut vcx);
            assert!(vcx.debug_bounds(PANEL).is_none(), "checking: {checking}");
        }
    }

    #[gpui::test]
    fn round_two_installed_clear_search_restores_focus_in_compact_header(cx: &mut TestAppContext) {
        use crate::components::app_card::press_card_key;
        let (view, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.navigate(ViewType::Installed, cx);
                    s.library
                        .set_installed_apps(vec![sample_installed("acme/tool", "Tool")]);
                    cx.notify();
                });

                let view = cx.new(|cx| InstalledView::new(store, window, cx));

                (view.clone(), Root::new(view, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(540.), px(720.)));
        vcx.update(|window, cx| {
            let input = view.update(cx, |v, cx| {
                v.set_search_query("missing-project", window, cx);
                v.search_input.clone()
            });
            window.draw(cx).clear(cx);
            window.focus(&input.read(cx).focus_handle(cx), cx);
        });
        assert!(vcx.debug_bounds("installed-search-clear").is_some());
        let tab = view.read_with(&vcx, |v, _| v.active_tab());
        press_card_key(&mut vcx, "tab");
        press_card_key(&mut vcx, "space");
        vcx.update(|window, cx| {
            let v = view.read(cx);
            assert!(v.search_query.is_empty());
            assert!(v.search_input.read(cx).value().is_empty());
            assert!(v.search_input.read(cx).focus_handle(cx).is_focused(window));
            assert_eq!(v.active_tab(), tab);
        });
        assert!(vcx.debug_bounds("installed-search-clear").is_none());
    }

    #[gpui::test]
    fn installed_view_platform_empty_focus_updates_and_core_events(cx: &mut TestAppContext) {
        let ((store, view), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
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

                let st_win = store.clone();

                let v = cx.new(|cx| InstalledView::new(st_win, window, cx));

                ((store, v.clone()), Root::new(v, window, cx))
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
                v.set_search_query("tool", window, cx);
            });
        });
        for width in [540., 700., 900.] {
            vcx.simulate_resize(size(px(width), px(800.)));
            for _ in 0..2 {
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
            let tabs = vcx.debug_bounds("installed-filter-tabs").unwrap();
            let search = vcx.debug_bounds("installed-search-box").unwrap();
            assert!(tabs.size.width > px(0.) && tabs.right() <= search.left());
            assert!(search.right() <= px(width));
            assert_eq!(
                vcx.debug_bounds("installed-date-acme/tool").is_some(),
                width > 640.
            );
            assert_eq!(
                vcx.debug_bounds("installed-method-acme/tool").is_some(),
                width > 640.
            );
        }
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
                    attempt_id: None,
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
