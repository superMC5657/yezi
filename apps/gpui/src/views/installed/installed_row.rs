//! 已安装应用行：平时只有图标、名称、版本与动作，安装方式、日期和路径在悬停时出现。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{
    status_icon, ActionButton, AppIconFrame, AppIconFrameSize, FlyoutMenu, FlyoutMenuItem,
    FocusRoom as _, APP_ROW_GAP_PX,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, CatalogStore, OpenModal};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::views::installed::changelog_drawer::render_changelog_drawer;
use crate::views::installed::inline_version_editor::InlineVersionEditor;
use crate::views::installed::manage_model::{
    format_install_method_label, is_installed_version_editable, resolve_installed_app_name,
    split_path_for_display,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, Anchor, AnyElement, App, ClipboardItem, Entity,
    InteractiveElement, IntoElement, MouseButton, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::rc::Rc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{InstalledApp, UpdateItem, UpdateRule};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmActionKind {
    Uninstall,
    Unmanage,
}

type RowEditVersionCb = Rc<dyn Fn(&str, &str, &mut Window, &mut App)>;
type RowCopyPathCb = Rc<dyn Fn(&str, &str, &mut App)>;
type RowToggleChangelogCb = Rc<dyn Fn(&str, &mut App)>;
type RowTriggerConfirmCb = Rc<dyn Fn(ConfirmActionKind, &str, &mut App)>;
type RowCancelConfirmCb = Rc<dyn Fn(&mut App)>;

#[derive(Clone)]
pub struct InstalledRowCallbacks {
    pub on_start_edit_version: RowEditVersionCb,
    pub on_copy_path: RowCopyPathCb,
    pub on_toggle_changelog: RowToggleChangelogCb,
    pub on_trigger_confirm: RowTriggerConfirmCb,
    pub on_cancel_confirm: RowCancelConfirmCb,
}

pub struct InstalledRowProps<'a> {
    pub app: &'a InstalledApp,
    pub catalog: &'a CatalogStore,
    pub compact_meta: bool,
    pub rule: Option<&'a UpdateRule>,
    pub update: Option<&'a UpdateItem>,
    pub changelog: Option<&'a super::MarkdownDocument>,
    pub is_copied: bool,
    pub is_updating_row: bool,
    pub is_uninstalling: bool,
    pub is_checking_or_updating_all: bool,
    pub pending_confirm: Option<ConfirmActionKind>,
    pub active_editor: Option<&'a Entity<InlineVersionEditor>>,
}

/// 版本号文本，`is_target` 为可更新到的版本，用品牌色。
pub fn render_version(
    text: impl Into<SharedString>,
    is_target: bool,
    theme: &YeziTheme,
) -> AnyElement {
    let palette = &theme.palette;
    let text = text.into();
    div()
        .debug_selector(|| format!("installed-version-{is_target}-{text}"))
        .flex_shrink_0()
        .max_w(px(160.0))
        .truncate()
        .font_features(crate::components::count_badge::tabular_nums())
        .text_size(theme.typography.xs)
        .text_color(if is_target {
            palette.brand_primary
        } else {
            palette.text_tertiary
        })
        .child(text)
        .into_any_element()
}

/// 行内次要信息平时透明，悬停整行才显示，占位始终保留，出现与消失都不推动布局。
/// `shown` 为真时一直可见：刚复制过路径，要让结果看得到。
/// 逐项设置而不是设在整段上，键盘走到复制路径时它才能单独显示。
fn on_row_hover<E: InteractiveElement + Styled>(item: E, group: &SharedString, shown: bool) -> E {
    if shown {
        return item;
    }
    item.opacity(0.0)
        .group_hover(group.clone(), |s| s.opacity(1.0))
}

fn format_installed_date(epoch_secs: i64) -> String {
    if epoch_secs <= 0 {
        return "-".to_string();
    }
    crate::utils::time::format_utc_date(epoch_secs)
}

pub fn render_installed_row(
    props: InstalledRowProps<'_>,
    callbacks: InstalledRowCallbacks,
    app_store: Entity<AppStore>,
    locale: Locale,
    theme: &YeziTheme,
    cx: &App,
) -> AnyElement {
    crate::frame_trace::count("build.installed_row");
    let palette = &theme.palette;
    let app = props.app;
    let key = canonical_lookup_id(&app.app_id);
    let summary = props.catalog.merged_by_key(&key);
    let display_name = resolve_installed_app_name(app, summary);
    let method_label = format_install_method_label(&app.install_method);
    let is_frozen = props.rule.is_some_and(|r| r.is_frozen);
    let is_hidden = props.rule.is_some_and(|r| r.is_hidden);
    let can_edit_version = is_installed_version_editable(app);
    let is_editing_this = props
        .active_editor
        .is_some_and(|e| e.read(cx).app_id() == app.app_id);

    let raw_icon = app
        .icon
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            summary
                .map(|s| s.core.icon.as_str())
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or("");
    let mut icon_frame = AppIconFrame::new(display_name.clone())
        .app_id(app.app_id.clone())
        .size(AppIconFrameSize::Md);
    icon_frame = icon_frame.icon_source(raw_icon);

    // The installed Debian package version is not the GitHub label.
    let current_ver_str = props
        .update
        .filter(|_| app.install_method != "deb")
        .map(|u| u.current_version.trim())
        .filter(|v| !v.is_empty())
        .or_else(|| {
            let v = app.version.trim();
            (!v.is_empty()).then_some(v)
        })
        .unwrap_or_else(|| t(locale, "installed.version_unknown"));

    let version_node: AnyElement = if is_editing_this {
        props
            .active_editor
            .unwrap()
            .read(cx)
            .render_inline(locale, theme, cx)
    } else if can_edit_version {
        let app_id = app.app_id.clone();
        let initial_ver = app.version.clone();
        let on_edit = Rc::clone(&callbacks.on_start_edit_version);
        let tip: SharedString = if app.version.trim().is_empty() {
            t(locale, "installed.click_to_set_version").into()
        } else {
            t(locale, "installed.click_to_edit_version").into()
        };
        div()
            .id(SharedString::from(format!("ver-edit-{}", app.app_id)))
            .text_focus(palette.focus_ring, tip.clone())
            .rounded(theme.radii.xs)
            .debug_selector(|| format!("ver-edit-{}", app.app_id))
            .flex_shrink_0()
            .cursor_pointer()
            .hover(|s| s.underline())
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_edit(&app_id, &initial_ver, window, cx);
            })
            .child(render_version(current_ver_str.to_string(), false, theme))
            .into_any_element()
    } else {
        render_version(current_ver_str.to_string(), false, theme)
    };

    let (path_head, path_tail) = split_path_for_display(&app.install_path);
    let date_text = t_args(
        locale,
        "installed.installed_date",
        &[("date", &format_installed_date(app.installed_at))],
    );

    let detail_id = app.app_id.clone();
    let store_detail = app_store.clone();
    let copy_id = app.app_id.clone();
    let copy_path = app.install_path.clone();
    let on_copy = Rc::clone(&callbacks.on_copy_path);

    let row_id = SharedString::from(format!("installed-row-{}", app.app_id));
    let hit_id = SharedString::from(format!("installed-row-hit-{}", app.app_id));
    let row_group: SharedString = format!("installed-row-grp-{}", app.app_id).into();

    let locked_tip: SharedString = t(locale, "installed.locked").into();
    let lock_mark = is_frozen.then(|| {
        div()
            .id(SharedString::from(format!("row-locked-{}", app.app_id)))
            .debug_selector(|| format!("row-locked-{}", app.app_id))
            .aria_label(locked_tip.clone())
            .flex_shrink_0()
            .text_color(palette.text_tertiary)
            .tooltip(move |window, cx| Tooltip::new(locked_tip.clone()).build(window, cx))
            .child(Icon::new(YeziIcon::Lock).size(px(12.0)))
    });
    let version = match props.update {
        Some(update) => h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.0))
            .child(version_node)
            .child(
                Icon::new(YeziIcon::ArrowRight)
                    .size(px(11.0))
                    .text_color(palette.text_tertiary),
            )
            .child(render_version(update.latest_version.clone(), true, theme))
            .into_any_element(),
        None => version_node,
    };
    let path_chip = (!app.install_path.trim().is_empty()).then(|| {
        h_flex()
            .id(SharedString::from(format!("path-copy-{}", app.app_id)))
            .text_focus(palette.focus_ring, t(locale, "installed.copy_path_tooltip"))
            .rounded(theme.radii.xs)
            .map(|chip| on_row_hover(chip, &row_group, props.is_copied))
            .min_w_0()
            .items_center()
            .gap(px(4.0))
            .cursor_pointer()
            .when(props.is_copied, |s| s.text_color(palette.status_success))
            .when(!props.is_copied, |s| {
                s.hover(|h| h.text_color(palette.text_primary))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                on_copy(&copy_id, &copy_path, cx);
            })
            .child(
                h_flex()
                    .min_w_0()
                    .when(!path_head.is_empty(), |this| {
                        this.child(div().min_w_0().truncate().child(path_head.to_string()))
                    })
                    .child(div().flex_shrink_0().child(path_tail.to_string())),
            )
            .child(
                Icon::new(if props.is_copied {
                    YeziIcon::Check
                } else {
                    YeziIcon::Copy
                })
                .size(px(11.0)),
            )
            .when(props.is_copied, |this| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .child(t(locale, "installed.copied_short").to_string()),
                )
            })
    });
    let self_managed = app.is_self_managed().then(|| {
        let tip: SharedString = t(locale, "installed.self_managed_tooltip").into();
        div()
            .id(SharedString::from(format!(
                "row-self-managed-{}",
                app.app_id
            )))
            .debug_selector(|| format!("row-self-managed-{}", app.app_id))
            .flex_shrink_0()
            .text_size(theme.typography.xs)
            .text_color(palette.text_tertiary)
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(t(locale, "installed.self_managed").to_string())
    });
    let extra = h_flex()
        .debug_selector(|| format!("installed-extra-{}", app.app_id))
        .min_w_0()
        .items_center()
        .gap(px(12.0))
        .overflow_hidden()
        .focus_room()
        .text_size(theme.typography.xs)
        .text_color(palette.text_tertiary)
        .when(!props.compact_meta, |line| {
            line.when(!method_label.is_empty() && self_managed.is_none(), |line| {
                line.child(
                    on_row_hover(div(), &row_group, props.is_copied)
                        .debug_selector(|| format!("installed-method-{}", app.app_id))
                        .flex_shrink_0()
                        .child(method_label.to_string()),
                )
            })
            .child(
                on_row_hover(div(), &row_group, props.is_copied)
                    .debug_selector(|| format!("installed-date-{}", app.app_id))
                    .flex_shrink_0()
                    .font_features(crate::components::count_badge::tabular_nums())
                    .child(date_text),
            )
        })
        .children(path_chip);

    v_flex()
        .id(row_id)
        .w_full()
        .pb(px(APP_ROW_GAP_PX))
        .child(
            h_flex()
                .id(hit_id)
                .debug_selector(|| format!("installed-{}", app.app_id))
                .card_focus(palette.focus_ring, display_name.clone())
                .group(row_group.clone())
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .px(px(8.0))
                .py(px(6.0))
                .rounded(theme.radii.xl)
                .cursor_pointer()
                .hover(|s| s.bg(palette.bg_hover))
                .on_click(move |_, _, cx| {
                    store_detail.update(cx, |s, cx| {
                        s.open_modal(
                            OpenModal::AppDetail {
                                app_id: detail_id.clone(),
                                force_refresh: false,
                            },
                            cx,
                        );
                    });
                })
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(10.0))
                        .child(icon_frame)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .min_w(px(56.0))
                                                .truncate()
                                                .text_size(theme.typography.md)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .group_hover(row_group, |s| s.underline())
                                                .child(display_name),
                                        )
                                        .children(lock_mark),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .min_h(theme.control(18.0))
                                        .overflow_hidden()
                                        .focus_room()
                                        .child(version)
                                        .children(self_managed)
                                        .child(extra),
                                ),
                        ),
                )
                .child(render_row_actions(
                    &props,
                    &callbacks,
                    app_store,
                    RowActionFlags {
                        is_frozen,
                        is_hidden,
                        can_edit_version,
                    },
                    locale,
                    theme,
                )),
        )
        .when_some(props.update.zip(props.changelog), |this, (update, body)| {
            this.child(render_changelog_drawer(update, body.clone(), locale, theme))
        })
        .into_any_element()
}

/// 行操作区的派生开关。
#[derive(Debug, Clone, Copy)]
pub struct RowActionFlags {
    pub is_frozen: bool,
    pub is_hidden: bool,
    pub can_edit_version: bool,
}

fn render_row_actions(
    props: &InstalledRowProps<'_>,
    callbacks: &InstalledRowCallbacks,
    app_store: Entity<AppStore>,
    state: RowActionFlags,
    locale: Locale,
    theme: &YeziTheme,
) -> AnyElement {
    let palette = &theme.palette;
    if props.is_uninstalling {
        return h_flex()
            .flex_shrink_0()
            .h(theme.space(28.0))
            .px(px(10.0))
            .gap(px(6.0))
            .items_center()
            .rounded(theme.radii.sm)
            .bg(palette.status_danger_bg)
            .text_color(palette.status_danger)
            .text_size(theme.typography.sm)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(status_icon(YeziIcon::LoaderCircle, px(13.0), None))
            .child(t(locale, "installed.uninstalling").to_string())
            .into_any_element();
    }

    if let Some(confirm_kind) = props.pending_confirm {
        return render_pending_confirm_actions(
            props.app,
            confirm_kind,
            callbacks,
            app_store,
            locale,
            theme,
        );
    }

    let menu_items = build_row_menu_items(
        props.app,
        props.update,
        props.is_updating_row,
        callbacks,
        &app_store,
        state,
        locale,
    );
    let more = FlyoutMenu::new(
        Button::new(SharedString::from(format!("row-more-{}", props.app.app_id)))
            .ghost()
            .xsmall()
            .size(theme.control(28.0))
            .icon(Icon::new(YeziIcon::MoreHorizontal).size(px(14.0)))
            .tooltip(t(locale, "installed.more_options_tooltip")),
    )
    .anchor(Anchor::TopRight)
    .min_width(px(210.0))
    .items(menu_items);

    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .map(|row| match props.update {
            Some(_) => row.children(render_update_buttons(props, callbacks, app_store, locale)),
            None => row.child(render_launch_button(props.app, app_store, locale)),
        })
        .child(more)
        .into_any_element()
}

fn render_pending_confirm_actions(
    app: &InstalledApp,
    confirm_kind: ConfirmActionKind,
    callbacks: &InstalledRowCallbacks,
    app_store: Entity<AppStore>,
    locale: Locale,
    theme: &YeziTheme,
) -> AnyElement {
    let palette = &theme.palette;
    let confirm_label = match confirm_kind {
        ConfirmActionKind::Uninstall => t(locale, "installed.confirm_uninstall"),
        ConfirmActionKind::Unmanage => t(locale, "installed.confirm_unmanage"),
    };
    let (bg, fg) = match confirm_kind {
        ConfirmActionKind::Uninstall => (palette.status_danger_bg, palette.status_danger),
        ConfirmActionKind::Unmanage => (palette.status_warning_bg, palette.status_warning),
    };
    let app_id_run = app.app_id.clone();
    let on_cancel = Rc::clone(&callbacks.on_cancel_confirm);

    let confirm_btn = h_flex()
        .id(SharedString::from(format!("confirm-act-{}", app.app_id)))
        .card_focus(palette.focus_ring, confirm_label)
        .h(theme.space(28.0))
        .px(px(10.0))
        .items_center()
        .rounded(theme.radii.sm)
        .bg(bg)
        .text_color(fg)
        .text_size(theme.typography.sm)
        .font_weight(FONT_WEIGHT_MEDIUM)
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            on_cancel(cx);
            app_store.update(cx, |s, cx| match confirm_kind {
                ConfirmActionKind::Uninstall => s.uninstall_app(&app_id_run, cx),
                ConfirmActionKind::Unmanage => s.unmanage_app(&app_id_run, cx),
            });
        })
        .child(confirm_label.to_string());

    let on_cancel_btn = Rc::clone(&callbacks.on_cancel_confirm);
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(confirm_btn)
        .child(
            Button::new(SharedString::from(format!("confirm-cancel-{}", app.app_id)))
                .ghost()
                .xsmall()
                .compact()
                .label(t(locale, "common.cancel"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    on_cancel_btn(cx);
                }),
        )
        .into_any_element()
}

fn build_row_menu_items(
    app: &InstalledApp,
    update: Option<&UpdateItem>,
    busy: bool,
    callbacks: &InstalledRowCallbacks,
    app_store: &Entity<AppStore>,
    state: RowActionFlags,
    locale: Locale,
) -> Vec<FlyoutMenuItem> {
    let RowActionFlags {
        is_frozen,
        is_hidden,
        can_edit_version,
    } = state;
    let mut menu_items: Vec<FlyoutMenuItem> = Vec::new();
    if update.is_some() {
        let id = app.app_id.clone();
        let store = app_store.clone();
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "installed.launch"), move |_, _, cx| {
                store.update(cx, |s, cx| {
                    s.launch_app(&id, cx);
                });
            })
            .icon(YeziIcon::Play),
        );
    }
    // 由它自己更新的程序不提供工具选项、锁定版本与卸载：这些都要改动或接管程序本体。
    let self_managed = app.is_self_managed();
    if !self_managed {
        let app_id = app.app_id.clone();
        let name = app.app_name.clone();
        let store = app_store.clone();
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "uninstall_review.tools"), move |_, _, cx| {
                store.update(cx, |s, cx| {
                    s.open_modal(
                        OpenModal::ToolOptions {
                            app_id: app_id.clone(),
                            name: name.clone(),
                        },
                        cx,
                    )
                });
            })
            .disabled(busy)
            .icon(YeziIcon::Terminal),
        );
    }
    {
        let id = app.app_id.clone();
        let store = app_store.clone();
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "installed.view_details"), move |_, _, cx| {
                store.update(cx, |s, cx| {
                    s.open_modal(
                        OpenModal::AppDetail {
                            app_id: id.clone(),
                            force_refresh: false,
                        },
                        cx,
                    );
                });
            })
            .icon(YeziIcon::ExternalLink),
        );
    }
    if !app.install_path.trim().is_empty() {
        let id = app.app_id.clone();
        let path = app.install_path.clone();
        let on_copy = Rc::clone(&callbacks.on_copy_path);
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "installed.copy_path_menu"), move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                on_copy(&id, &path, cx);
            })
            .icon(YeziIcon::Copy),
        );
    }
    if can_edit_version {
        let id = app.app_id.clone();
        let ver = app.version.clone();
        let on_edit = Rc::clone(&callbacks.on_start_edit_version);
        let label = if app.version.trim().is_empty() {
            t(locale, "installed.set_version")
        } else {
            t(locale, "installed.edit_version")
        };
        menu_items.push(
            FlyoutMenuItem::action(label, move |_, window, cx| {
                on_edit(&id, &ver, window, cx);
            })
            .icon(YeziIcon::Pencil),
        );

        let probe_id = app.app_id.clone();
        let store_probe = app_store.clone();
        let probe_label = if app.version.trim().is_empty() {
            t(locale, "installed.probe_version")
        } else {
            t(locale, "installed.reprobe_version")
        };
        menu_items.push(
            FlyoutMenuItem::action(probe_label, move |_, _, cx| {
                store_probe.update(cx, |s, cx| {
                    s.probe_app_version(&probe_id, cx);
                });
            })
            .icon(YeziIcon::Search),
        );
    }

    menu_items.push(FlyoutMenuItem::separator());

    if let Some(upd) = update {
        let id = app.app_id.clone();
        let ver = upd.latest_version.clone();
        let store = app_store.clone();
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "installed.skip_version"), move |_, _, cx| {
                store.update(cx, |s, cx| {
                    s.set_app_skip_version(&id, Some(&ver), false, cx);
                });
            })
            .icon(YeziIcon::SkipForward),
        );
    }
    if is_frozen || !self_managed {
        let id = app.app_id.clone();
        let next_frozen = !is_frozen;
        let store = app_store.clone();
        menu_items.push(
            FlyoutMenuItem::action(
                if is_frozen {
                    t(locale, "installed.unlock_version")
                } else {
                    t(locale, "installed.lock_version")
                },
                move |_, _, cx| {
                    store.update(cx, |s, cx| {
                        s.set_app_frozen(&id, next_frozen, false, cx);
                    });
                },
            )
            .icon(if is_frozen {
                YeziIcon::Unlock
            } else {
                YeziIcon::Lock
            }),
        );
    }
    {
        let id = app.app_id.clone();
        let next_hidden = !is_hidden;
        let store = app_store.clone();
        menu_items.push(
            FlyoutMenuItem::action(
                if is_hidden {
                    t(locale, "installed.unhide_app")
                } else {
                    t(locale, "installed.hide_app")
                },
                move |_, _, cx| {
                    store.update(cx, |s, cx| {
                        s.set_app_hidden(&id, next_hidden, false, cx);
                    });
                },
            )
            .icon(if is_hidden {
                YeziIcon::Eye
            } else {
                YeziIcon::EyeOff
            }),
        );
    }

    menu_items.push(FlyoutMenuItem::separator());
    if !self_managed {
        let id = app.app_id.clone();
        let on_confirm = Rc::clone(&callbacks.on_trigger_confirm);
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "installed.uninstall"), move |_, _, cx| {
                on_confirm(ConfirmActionKind::Uninstall, &id, cx);
            })
            .disabled(busy)
            .icon(YeziIcon::Trash2)
            .danger(),
        );
    }
    {
        let id = app.app_id.clone();
        let on_confirm = Rc::clone(&callbacks.on_trigger_confirm);
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "installed.unmanage"), move |_, _, cx| {
                on_confirm(ConfirmActionKind::Unmanage, &id, cx);
            })
            .disabled(busy)
            .icon(YeziIcon::MinusCircle)
            .danger(),
        );
    }

    menu_items
}

/// 有更新的行：日志开关与「更新」。
fn render_update_buttons(
    props: &InstalledRowProps<'_>,
    callbacks: &InstalledRowCallbacks,
    app_store: Entity<AppStore>,
    locale: Locale,
) -> [ActionButton; 2] {
    let app_id = &props.app.app_id;
    let log_open = props.changelog.is_some();
    let log = {
        let id = app_id.clone();
        let on_log = Rc::clone(&callbacks.on_toggle_changelog);
        ActionButton::icon_only(
            SharedString::from(format!("row-log-{app_id}")),
            YeziIcon::FileText,
            t(
                locale,
                if log_open {
                    "installed.collapse_changelog"
                } else {
                    "installed.view_changelog"
                },
            ),
        )
        .toggled(log_open)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            on_log(&id, cx);
        })
    };
    let update = {
        let id = app_id.clone();
        let button = ActionButton::new(
            SharedString::from(format!("row-upd-{app_id}")),
            t(
                locale,
                if props.is_updating_row {
                    "installed.updating"
                } else {
                    "installed.update_now"
                },
            ),
        );
        if props.is_updating_row {
            button.icon(YeziIcon::LoaderCircle)
        } else {
            button
        }
        .disabled(props.is_updating_row || props.is_checking_or_updating_all)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            app_store.update(cx, |s, cx| {
                s.apply_update(&id, cx);
            });
        })
    };
    [log, update]
}

fn render_launch_button(
    app: &InstalledApp,
    app_store: Entity<AppStore>,
    locale: Locale,
) -> ActionButton {
    let id = app.app_id.clone();
    ActionButton::icon_only(
        SharedString::from(format!("row-launch-{}", app.app_id)),
        YeziIcon::Play,
        t(locale, "installed.launch"),
    )
    .on_click(move |_, _, cx| {
        cx.stop_propagation();
        app_store.update(cx, |s, cx| {
            s.launch_app(&id, cx);
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn more_menu_has_one_tool_entry_and_only_moves_launch_for_updates(
        cx: &mut gpui::TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            AppStore::init(cx)
        });
        let app = super::super::tests::sample_installed("org/tool", "Tool");
        let update = UpdateItem {
            app_id: app.app_id.clone(),
            app_name: app.app_name.clone(),
            current_version: app.version.clone(),
            latest_version: "2".into(),
            changelog: String::new(),
            icon: None,
            icon_bg: None,
        };
        let callbacks = InstalledRowCallbacks {
            on_start_edit_version: Rc::new(|_, _, _, _| {}),
            on_copy_path: Rc::new(|_, _, _| {}),
            on_toggle_changelog: Rc::new(|_, _| {}),
            on_trigger_confirm: Rc::new(|_, _, _| {}),
            on_cancel_confirm: Rc::new(|_| {}),
        };
        for available in [None, Some(&update)] {
            let items = build_row_menu_items(
                &app,
                available,
                true,
                &callbacks,
                &store,
                RowActionFlags {
                    is_frozen: false,
                    is_hidden: false,
                    can_edit_version: false,
                },
                Locale::ZhCn,
            );
            for key in [
                "uninstall_review.tools",
                "installed.uninstall",
                "installed.unmanage",
            ] {
                let expected = t(Locale::ZhCn, key);
                assert!(items.iter().any(|item| matches!(item, FlyoutMenuItem::Action { label, disabled: true, .. } if label.as_ref() == expected)));
            }
            let labels: Vec<&str> = items
                .iter()
                .map(|item| match item {
                    FlyoutMenuItem::Action { label, .. } => label.as_ref(),
                    FlyoutMenuItem::Separator => "|",
                    FlyoutMenuItem::Label(_) => panic!("unexpected heading"),
                })
                .collect();
            let mut expected = vec![
                "终端与工具选项",
                "查看应用详情",
                "复制安装路径",
                "|",
                "锁定版本",
                "隐藏应用",
                "|",
                "卸载",
                "取消管理",
            ];
            if available.is_some() {
                expected.insert(4, "跳过此版本");
                expected.insert(0, "启动");
            }
            assert_eq!(labels, expected);
        }
    }
}
