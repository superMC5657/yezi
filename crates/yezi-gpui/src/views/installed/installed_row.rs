//! 已安装应用行组件（`InstalledRow`）：图标、名称、版本差异/内联编辑器、安装方式标签、路径省略与操作菜单。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{
    AppIconFrame, AppIconFrameSize, FlyoutMenu, FlyoutMenuItem, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{
    is_local_image_path, is_remote_http_url, AppStore, OpenModal,
};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::views::installed::changelog_drawer::render_changelog_drawer;
use crate::views::installed::inline_version_editor::InlineVersionEditor;
use crate::views::installed::manage_model::{
    format_install_method_label, is_installed_version_editable, is_node_pm_source,
    resolve_installed_app_name, split_path_for_display,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, Anchor, AnyElement, App, ClipboardItem, Entity,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{AppSummary, InstalledApp, UpdateItem, UpdateRule};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmActionKind {
    Uninstall,
    Unmanage,
    Probe,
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
    pub catalog_by_id: &'a HashMap<String, AppSummary>,
    pub rule: Option<&'a UpdateRule>,
    pub update: Option<&'a UpdateItem>,
    pub is_changelog_open: bool,
    pub is_copied: bool,
    pub is_updating_row: bool,
    pub is_uninstalling: bool,
    pub is_checking_or_updating_all: bool,
    pub pending_confirm: Option<ConfirmActionKind>,
    pub active_editor: Option<&'a Entity<InlineVersionEditor>>,
}

fn format_installed_date(epoch_secs: i64) -> String {
    if epoch_secs <= 0 {
        return "-".to_string();
    }
    let days = epoch_secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}

pub fn render_installed_row(
    props: InstalledRowProps<'_>,
    callbacks: InstalledRowCallbacks,
    app_store: Entity<AppStore>,
    locale: Locale,
    theme: &YeziTheme,
    cx: &App,
) -> AnyElement {
    let palette = &theme.palette;
    let app = props.app;
    let key = canonical_lookup_id(&app.app_id);
    let display_name = resolve_installed_app_name(app, props.catalog_by_id);
    let method_label = format_install_method_label(&app.install_method);
    let is_frozen = props.rule.is_some_and(|r| r.is_frozen);
    let is_hidden = props.rule.is_some_and(|r| r.is_hidden);
    let can_edit_version = is_installed_version_editable(app);
    let is_node_pm = is_node_pm_source(&app.install_method);
    let is_editing_this = props
        .active_editor
        .is_some_and(|e| e.read(cx).app_id() == app.app_id);

    let raw_icon = app
        .icon
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            props
                .catalog_by_id
                .get(&key)
                .map(|s| s.core.icon.as_str())
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or("");
    let mut icon_frame = AppIconFrame::new(display_name.clone())
        .app_id(app.app_id.clone())
        .size(AppIconFrameSize::Md);
    if is_remote_http_url(raw_icon) {
        icon_frame = icon_frame.remote_url_hint(raw_icon.to_string());
    } else if !raw_icon.is_empty() {
        let p = PathBuf::from(raw_icon);
        if is_local_image_path(&p) {
            icon_frame = icon_frame.local_path(Some(p));
        }
    }

    let current_ver_str = props
        .update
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
        Button::new(SharedString::from(format!("ver-edit-{}", app.app_id)))
            .ghost()
            .xsmall()
            .compact()
            .label(current_ver_str.to_string())
            .icon(Icon::new(YeziIcon::Pencil).size(px(10.0)))
            .tooltip(if app.version.trim().is_empty() {
                t(locale, "installed.click_to_set_version")
            } else {
                t(locale, "installed.click_to_edit_version")
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_edit(&app_id, &initial_ver, window, cx);
            })
            .into_any_element()
    } else {
        StatusTag::new(current_ver_str.to_string())
            .tone(NoticeTone::Info)
            .into_any_element()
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

    v_flex()
        .id(row_id)
        .w_full()
        .border_b_1()
        .border_color(palette.border_subtle)
        .child(
            h_flex()
                .id(hit_id)
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .px(px(14.0))
                .py(px(10.0))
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
                        .gap(px(12.0))
                        .child(icon_frame)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .flex_wrap()
                                        .child(
                                            div()
                                                .text_size(theme.typography.base)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child(display_name),
                                        )
                                        .child(version_node)
                                        .when_some(props.update, |this, upd| {
                                            this.child(
                                                Icon::new(YeziIcon::ArrowRight)
                                                    .size(px(12.0))
                                                    .text_color(palette.text_tertiary),
                                            )
                                            .child(
                                                StatusTag::new(upd.latest_version.clone())
                                                    .tone(NoticeTone::Success),
                                            )
                                        })
                                        .when(!method_label.is_empty(), |this| {
                                            this.child(
                                                StatusTag::new(method_label)
                                                    .tone(NoticeTone::Info),
                                            )
                                        })
                                        .when(is_frozen, |this| {
                                            this.child(
                                                StatusTag::new(t(locale, "installed.locked"))
                                                    .tone(NoticeTone::Warning),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(date_text),
                                        )
                                        .when(!app.install_path.trim().is_empty(), |this| {
                                            let open_path = PathBuf::from(&app.install_path);
                                            let store_open = app_store.clone();
                                            this.child(
                                                div()
                                                    .text_size(theme.typography.xs)
                                                    .text_color(palette.text_tertiary)
                                                    .child("·"),
                                            )
                                            .child(
                                                h_flex()
                                                    .id(SharedString::from(format!(
                                                        "path-copy-{}",
                                                        app.app_id
                                                    )))
                                                    .min_w_0()
                                                    .max_w(px(360.0))
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(theme.radii.xs)
                                                    .hover(|s| s.bg(palette.bg_fill_control_hover))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        |_, _, cx| cx.stop_propagation(),
                                                    )
                                                    .on_click(move |_, _, cx| {
                                                        cx.stop_propagation();
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                copy_path.clone(),
                                                            ),
                                                        );
                                                        on_copy(&copy_id, &copy_path, cx);
                                                    })
                                                    .when(!path_head.is_empty(), |this| {
                                                        this.child(
                                                            div()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(theme.typography.xs)
                                                                .text_color(palette.text_tertiary)
                                                                .child(path_head.to_string()),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_size(theme.typography.xs)
                                                            .font_weight(FONT_WEIGHT_MEDIUM)
                                                            .text_color(palette.text_secondary)
                                                            .child(path_tail.to_string()),
                                                    )
                                                    .child(
                                                        Icon::new(if props.is_copied {
                                                            YeziIcon::Check
                                                        } else {
                                                            YeziIcon::Copy
                                                        })
                                                        .size(px(11.0))
                                                        .text_color(if props.is_copied {
                                                            palette.status_success
                                                        } else {
                                                            palette.text_tertiary
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                Button::new(SharedString::from(format!(
                                                    "open-folder-{}",
                                                    app.app_id
                                                )))
                                                .ghost()
                                                .xsmall()
                                                .compact()
                                                .icon(Icon::new(YeziIcon::FolderOpen).size(px(11.0)))
                                                .tooltip(t(locale, "detail.install.reveal_folder_title"))
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    if let Some(global) = YeziGlobal::try_global(cx)
                                                    {
                                                        let res = if open_path.is_file() {
                                                            global
                                                                .core
                                                                .installer()
                                                                .show_file_in_folder(&open_path)
                                                        } else {
                                                            global
                                                                .core
                                                                .installer()
                                                                .open_folder(&open_path)
                                                        };
                                                        if let Err(err) = res {
                                                            store_open.update(cx, |s, cx| {
                                                                s.emit_toast(
                                                                    t_args(
                                                                        Locale::current(cx),
                                                                        "installed.open_folder_failed",
                                                                        &[(
                                                                            "error",
                                                                            err.to_string()
                                                                                .as_str(),
                                                                        )],
                                                                    ),
                                                                    NoticeTone::Error,
                                                                    cx,
                                                                );
                                                            });
                                                        }
                                                    }
                                                }),
                                            )
                                        }),
                                ),
                        ),
                )
                .child(render_row_actions(
                    &props,
                    &callbacks,
                    app_store.clone(),
                    is_frozen,
                    is_hidden,
                    can_edit_version,
                    is_node_pm,
                    locale,
                )),
        )
        .when(props.is_changelog_open, |this| {
            if let Some(upd) = props.update {
                this.child(render_changelog_drawer(upd, app_store, locale, theme))
            } else {
                this
            }
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_row_actions(
    props: &InstalledRowProps<'_>,
    callbacks: &InstalledRowCallbacks,
    app_store: Entity<AppStore>,
    is_frozen: bool,
    is_hidden: bool,
    can_edit_version: bool,
    is_node_pm: bool,
    locale: Locale,
) -> AnyElement {
    let app = props.app;
    if let Some(confirm_kind) = props.pending_confirm {
        let confirm_label = match confirm_kind {
            ConfirmActionKind::Uninstall => t(locale, "installed.confirm_uninstall"),
            ConfirmActionKind::Unmanage => t(locale, "installed.confirm_unmanage"),
            ConfirmActionKind::Probe => t(locale, "installed.confirm_probe_version"),
        };
        let app_id_run = app.app_id.clone();
        let store_run = app_store.clone();
        let on_cancel = Rc::clone(&callbacks.on_cancel_confirm);

        let btn = Button::new(SharedString::from(format!("confirm-act-{}", app.app_id)))
            .xsmall()
            .compact()
            .label(confirm_label);
        let btn = match confirm_kind {
            ConfirmActionKind::Probe => btn.warning(),
            ConfirmActionKind::Uninstall | ConfirmActionKind::Unmanage => btn.danger(),
        }
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            on_cancel(cx);
            store_run.update(cx, |s, cx| match confirm_kind {
                ConfirmActionKind::Uninstall => s.uninstall_app(&app_id_run, cx),
                ConfirmActionKind::Unmanage => s.unmanage_app(&app_id_run, cx),
                ConfirmActionKind::Probe => s.probe_app_version(&app_id_run, cx),
            });
        });

        let on_cancel_btn = Rc::clone(&callbacks.on_cancel_confirm);
        return h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(btn)
            .child(
                Button::new(SharedString::from(format!("confirm-cancel-{}", app.app_id)))
                    .ghost()
                    .xsmall()
                    .compact()
                    .icon(Icon::new(YeziIcon::X).size(px(12.0)))
                    .tooltip(t(locale, "installed.cancel_confirm_tooltip"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        on_cancel_btn(cx);
                    }),
            )
            .into_any_element();
    }

    let mut menu_items: Vec<FlyoutMenuItem> = Vec::new();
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
    }
    {
        let id = app.app_id.clone();
        let on_confirm = Rc::clone(&callbacks.on_trigger_confirm);
        let label = if app.version.trim().is_empty() {
            t(locale, "installed.probe_version")
        } else {
            t(locale, "installed.reprobe_version")
        };
        menu_items.push(
            FlyoutMenuItem::action(label, move |_, _, cx| {
                on_confirm(ConfirmActionKind::Probe, &id, cx);
            })
            .icon(YeziIcon::Search),
        );
    }

    menu_items.push(FlyoutMenuItem::separator());

    if let Some(upd) = props.update {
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
    {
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
    {
        let id = app.app_id.clone();
        let on_confirm = Rc::clone(&callbacks.on_trigger_confirm);
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "installed.uninstall"), move |_, _, cx| {
                on_confirm(ConfirmActionKind::Uninstall, &id, cx);
            })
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
            .icon(YeziIcon::MinusCircle)
            .danger(),
        );
    }

    let launch_id = app.app_id.clone();
    let store_launch = app_store.clone();

    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when_some(props.update, |this, _upd| {
            let upd_id = app.app_id.clone();
            let store_upd = app_store.clone();
            let log_id = app.app_id.clone();
            let on_log = Rc::clone(&callbacks.on_toggle_changelog);
            this.child(
                Button::new(SharedString::from(format!("row-upd-{}", app.app_id)))
                    .primary()
                    .xsmall()
                    .compact()
                    .disabled(props.is_updating_row || props.is_checking_or_updating_all)
                    .icon(Icon::new(YeziIcon::Download).size(px(12.0)))
                    .label(if props.is_updating_row {
                        t(locale, "installed.updating")
                    } else {
                        t(locale, "installed.update_now")
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        store_upd.update(cx, |s, cx| {
                            s.apply_update(&upd_id, cx);
                        });
                    }),
            )
            .child(
                Button::new(SharedString::from(format!("row-log-{}", app.app_id)))
                    .ghost()
                    .xsmall()
                    .compact()
                    .icon(Icon::new(YeziIcon::FileText).size(px(13.0)))
                    .tooltip(if props.is_changelog_open {
                        t(locale, "installed.collapse_changelog")
                    } else {
                        t(locale, "installed.view_changelog")
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        on_log(&log_id, cx);
                    }),
            )
        })
        .child(
            Button::new(SharedString::from(format!("row-launch-{}", app.app_id)))
                .secondary()
                .xsmall()
                .compact()
                .disabled(props.is_uninstalling)
                .icon(
                    Icon::new(if is_node_pm {
                        YeziIcon::Terminal
                    } else {
                        YeziIcon::Play
                    })
                    .size(px(12.0)),
                )
                .label(if props.is_uninstalling {
                    t(locale, "installed.uninstalling")
                } else {
                    t(locale, "installed.launch")
                })
                .tooltip(t(locale, "installed.launch_tooltip"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    store_launch.update(cx, |s, cx| {
                        s.launch_app(&launch_id, cx);
                    });
                }),
        )
        .child(
            FlyoutMenu::new(
                Button::new(SharedString::from(format!("row-more-{}", app.app_id)))
                    .ghost()
                    .xsmall()
                    .compact()
                    .icon(Icon::new(YeziIcon::MoreHorizontal).size(px(14.0)))
                    .tooltip(t(locale, "installed.more_options_tooltip")),
            )
            .anchor(Anchor::TopRight)
            .items(menu_items),
        )
        .into_any_element()
}
