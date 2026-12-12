//! `AppDetailModal` 安装/便携/仅下载/启动/卸载控制条：实时双向绑定 `DownloadStore` 进度与取消，
//! 承载「资产 N」抽屉切换按钮与便携自定义目录选择。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, CountBadge, InlineConfirmButton, InlineConfirmVariant, InlineNotice,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{AppDetailModal, DetailSnapshot};
use crate::stores::{AppStore, DownloadTaskItem, DownloadTaskMode, DownloadTaskStatus};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::{
    classify_asset_action, format_bytes, host_arch, host_os, AssetActionKind,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, Context, Entity, IntoElement,
    ParentElement as _, SharedString, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::path::PathBuf;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::ReleaseAsset;

/// 安装/下载控制条渲染所需的视图状态。
pub struct InstallActionsProps<'a> {
    pub primary_asset: Option<&'a ReleaseAsset>,
    pub selected_asset_name: Option<&'a str>,
    pub total_assets_count: usize,
    pub show_all_assets: bool,
    pub portable_dir: Option<&'a PathBuf>,
    pub is_loading: bool,
}

fn render_cancel_download_button(
    locale: Locale,
    is_cancelling: bool,
    app_id: String,
    app_store: Entity<AppStore>,
) -> Button {
    let cancel_lbl: SharedString = if is_cancelling {
        t(locale, "detail.install.cancelling_download_btn").into()
    } else {
        t(locale, "detail.install.cancel_download").into()
    };
    Button::new("detail-cancel-download")
        .secondary()
        .small()
        .disabled(is_cancelling)
        .label(cancel_lbl)
        .on_click(move |_, _, cx| {
            app_store.update(cx, |s, cx| {
                s.cancel_download(&app_id, cx);
            });
        })
}

pub fn render_install_actions(
    snap: &DetailSnapshot,
    props: InstallActionsProps<'_>,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    let InstallActionsProps {
        primary_asset,
        selected_asset_name,
        total_assets_count,
        show_all_assets,
        portable_dir,
        is_loading,
    } = props;
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    let key = canonical_lookup_id(&snap.id);
    let store = snap.app_store.read(cx);
    let is_installed = store.library.is_installed(&snap.id);
    let is_installing = store.library.installing_app_ids.contains(&key);
    let is_uninstalling = store.library.uninstalling_app_ids.contains(&key);
    let active_task: Option<DownloadTaskItem> = store.downloads.get(&snap.id).cloned();

    let is_task_downloading = active_task
        .as_ref()
        .is_some_and(|t| t.status == DownloadTaskStatus::Downloading);
    let is_task_installing = active_task
        .as_ref()
        .is_some_and(|t| t.status == DownloadTaskStatus::Installing);
    let is_cancelling = active_task.as_ref().is_some_and(|t| t.is_cancelling);
    let is_busy = is_installing || is_task_downloading || is_task_installing;

    let completed_download_path: Option<PathBuf> = active_task
        .as_ref()
        .filter(|t| {
            t.mode == DownloadTaskMode::DownloadOnly && t.status == DownloadTaskStatus::Completed
        })
        .and_then(|t| t.file_path.clone());

    let os = host_os();
    let arch = host_arch();

    let action_kind = primary_asset
        .map(|a| classify_asset_action(a, os))
        .unwrap_or(AssetActionKind::Install);

    let status_text: String = if is_loading && primary_asset.is_none() {
        t(locale, "detail.install.fetching_releases").to_string()
    } else if primary_asset.is_none() {
        t(locale, "detail.install.no_matching_asset").to_string()
    } else if is_installed {
        t(locale, "detail.install.ready").to_string()
    } else if let Some(asset) = primary_asset {
        if selected_asset_name.is_some() {
            if action_kind == AssetActionKind::DownloadOnly {
                t_args(
                    locale,
                    "detail.install.selected_file_download_only",
                    &[("os", &asset.os), ("arch", &asset.arch)],
                )
            } else {
                t_args(
                    locale,
                    "detail.install.selected_package",
                    &[("os", &asset.os), ("arch", &asset.arch)],
                )
            }
        } else if action_kind == AssetActionKind::DownloadOnly {
            t_args(
                locale,
                "detail.install.download_version",
                &[("os", &asset.os), ("arch", &asset.arch)],
            )
        } else {
            t_args(
                locale,
                "detail.install.recommended_version",
                &[("os", os), ("arch", arch)],
            )
        }
    } else {
        t(locale, "detail.install.no_matching_asset").to_string()
    };

    let primary_name = primary_asset.map(|a| a.name.clone()).unwrap_or_else(|| {
        t_args(
            locale,
            "detail.install.latest_package",
            &[("name", snap.name.as_str())],
        )
    });

    let app_id_launch = snap.id.clone();
    let app_id_uninstall = snap.id.clone();
    let app_id_install = snap.id.clone();
    let app_id_download = snap.id.clone();
    let app_id_cancel = snap.id.clone();
    let selected_for_install = primary_asset.map(|a| a.name.clone());
    let selected_for_dl = primary_asset.map(|a| a.name.clone());
    let custom_dir_for_install = portable_dir.cloned();
    let store_launch = snap.app_store.clone();
    let store_uninstall = snap.app_store.clone();
    let store_install = snap.app_store.clone();
    let store_download = snap.app_store.clone();
    let store_cancel = snap.app_store.clone();

    let progress_bar = active_task.as_ref().filter(|t| {
        matches!(
            t.status,
            DownloadTaskStatus::Downloading | DownloadTaskStatus::Installing
        )
    });

    let err_notice = active_task
        .as_ref()
        .filter(|t| t.status == DownloadTaskStatus::Error)
        .and_then(|t| t.message.clone());

    v_flex()
        .w_full()
        .px(px(16.0))
        .py(px(12.0))
        .gap(px(10.0))
        .rounded(theme.radii.lg)
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.card_bg_subtle)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    // 左侧两行堆叠：上行状态说明，下行资产文件名
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(
                            div()
                                .truncate()
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_secondary)
                                .child(status_text),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(px(8.0))
                                .child(if is_loading && primary_asset.is_none() {
                                    skeleton_box(px(240.0).into(), px(18.0).into(), cx)
                                        .into_any_element()
                                } else {
                                    div()
                                        .truncate()
                                        .text_size(theme.typography.base)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(primary_name)
                                        .into_any_element()
                                })
                                .when(
                                    action_kind == AssetActionKind::Portable && !is_installed,
                                    |row| {
                                        let dir_label: String = portable_dir
                                            .map(|p| p.to_string_lossy().to_string())
                                            .unwrap_or_else(|| {
                                                t(locale, "settings.browse").to_string()
                                            });
                                        row.child(
                                            Button::new("detail-pick-portable-dir")
                                                .secondary()
                                                .xsmall()
                                                .compact()
                                                .icon(
                                                    Icon::new(YeziIcon::FolderOpen).size(px(12.0)),
                                                )
                                                .label(SharedString::from(dir_label))
                                                .tooltip(SharedString::from(t(
                                                    locale,
                                                    "settings.select_portable_dir",
                                                )))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.pick_portable_dir(cx);
                                                })),
                                        )
                                    },
                                ),
                        ),
                )
                .child(
                    // 右侧按钮组：[资产 N] + [卸载 | 启动] 或 [下载/安装]
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .when(total_assets_count > 1, |row| {
                            let mut btn = Button::new("detail-toggle-all-assets")
                                .secondary()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_show_all_assets(cx);
                                }));
                            if show_all_assets {
                                btn = btn.label(SharedString::from(t(
                                    locale,
                                    "detail.install.collapse_assets",
                                )));
                            } else {
                                btn = btn
                                    .tooltip(SharedString::from(t(
                                        locale,
                                        "detail.install.all_assets_title",
                                    )))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(t(locale, "detail.install.all_assets"))
                                            .child(CountBadge::new(total_assets_count)),
                                    );
                            }
                            row.child(btn)
                        })
                        .when_some(completed_download_path, |r, path| {
                            r.child(
                                Button::new("detail-reveal-download")
                                    .secondary()
                                    .small()
                                    .icon(Icon::new(YeziIcon::FolderOpen).size(px(13.0)))
                                    .label(SharedString::from(t(
                                        locale,
                                        "detail.install.open_folder",
                                    )))
                                    .on_click(move |_, _, cx| {
                                        if let Some(global) = YeziGlobal::try_global(cx) {
                                            let _ =
                                                global.core.installer().show_file_in_folder(&path);
                                        }
                                    }),
                            )
                        })
                        .when(is_installed, |row| {
                            let app_cancel = app_id_cancel.clone();
                            let st_cancel = store_cancel.clone();
                            row.child(
                                InlineConfirmButton::new(
                                    "detail-uninstall-btn",
                                    if is_uninstalling {
                                        t(locale, "detail.install.uninstalling")
                                    } else {
                                        t(locale, "detail.install.uninstall_btn")
                                    },
                                    t(locale, "detail.install.confirm_uninstall"),
                                    move |_, _, cx| {
                                        store_uninstall.update(cx, |s, cx| {
                                            s.uninstall_app(&app_id_uninstall, cx);
                                        });
                                    },
                                )
                                .variant(InlineConfirmVariant::Danger)
                                .outline(true)
                                .confirm_variant(InlineConfirmVariant::Danger)
                                .disabled(is_uninstalling)
                                .compact(),
                            )
                            // 卸载与主操作「启动」之间留竖向分隔，避免误触相邻危险按钮
                            .child(
                                div()
                                    .w(px(1.0))
                                    .h(px(18.0))
                                    .mx(px(4.0))
                                    .bg(palette.border_highlight)
                                    .flex_shrink_0(),
                            )
                            .when(is_task_downloading, |r| {
                                r.child(render_cancel_download_button(
                                    locale,
                                    is_cancelling,
                                    app_cancel,
                                    st_cancel,
                                ))
                            })
                            .child(
                                Button::new("detail-launch-btn")
                                    .primary()
                                    .small()
                                    .min_w(px(56.0))
                                    .disabled(is_uninstalling)
                                    .label(SharedString::from(t(locale, "app.launch")))
                                    .on_click(move |_, _, cx| {
                                        store_launch.update(cx, |s, cx| {
                                            s.launch_app(&app_id_launch, cx);
                                        });
                                    }),
                            )
                        })
                        .when(!is_installed, |row| {
                            let has_asset = primary_asset.is_some();
                            let app_cancel = app_id_cancel.clone();
                            let st_cancel = store_cancel.clone();
                            let primary_label: SharedString = if is_busy {
                                if is_task_downloading {
                                    t(locale, "detail.install.downloading_btn").into()
                                } else {
                                    t(locale, "detail.install.installing_btn").into()
                                }
                            } else if !has_asset && !is_loading {
                                t(locale, "detail.install.no_assets_available").into()
                            } else {
                                match action_kind {
                                    AssetActionKind::Install => {
                                        t(locale, "detail.install.install").into()
                                    }
                                    AssetActionKind::Portable => {
                                        t(locale, "modal_copy.portable_install").into()
                                    }
                                    AssetActionKind::DownloadOnly => {
                                        t(locale, "detail.install.download").into()
                                    }
                                }
                            };
                            row.when(is_task_downloading, |r| {
                                r.child(render_cancel_download_button(
                                    locale,
                                    is_cancelling,
                                    app_cancel,
                                    st_cancel,
                                ))
                            })
                            .when(
                                has_asset && action_kind != AssetActionKind::DownloadOnly,
                                |r| {
                                    let dl_app = app_id_download.clone();
                                    let dl_asset = selected_for_dl.clone();
                                    let st_dl = store_download.clone();
                                    r.child(
                                        Button::new("detail-download-only-btn")
                                            .secondary()
                                            .small()
                                            .disabled(is_busy)
                                            .icon(Icon::new(YeziIcon::Download).size(px(13.0)))
                                            .tooltip(SharedString::from(t(
                                                locale,
                                                "detail.install.download_only_title",
                                            )))
                                            .on_click(move |_, _, cx| {
                                                st_dl.update(cx, |s, cx| {
                                                    s.download_asset_only(
                                                        &dl_app,
                                                        dl_asset.clone(),
                                                        cx,
                                                    );
                                                });
                                            }),
                                    )
                                },
                            )
                            .child(
                                Button::new("detail-primary-action-btn")
                                    .primary()
                                    .small()
                                    .min_w(px(56.0))
                                    .disabled(is_busy || !has_asset)
                                    .label(primary_label)
                                    .on_click(move |_, _, cx| match action_kind {
                                        AssetActionKind::DownloadOnly => {
                                            store_install.update(cx, |s, cx| {
                                                s.download_asset_only(
                                                    &app_id_install,
                                                    selected_for_install.clone(),
                                                    cx,
                                                );
                                            });
                                        }
                                        AssetActionKind::Install | AssetActionKind::Portable => {
                                            store_install.update(cx, |s, cx| {
                                                s.install_app_with_options(
                                                    &app_id_install,
                                                    selected_for_install.clone(),
                                                    custom_dir_for_install.clone(),
                                                    false,
                                                    false,
                                                    cx,
                                                );
                                            });
                                        }
                                    }),
                            )
                        }),
                ),
        )
        .when_some(progress_bar, |col, task| {
            let pct = if task.total_bytes > 0 {
                (task.downloaded_bytes as f64 / task.total_bytes as f64 * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            let pct_f = (pct / 100.0).clamp(0.0, 1.0) as f32;
            let speed_text = if task.speed_bytes_per_sec > 0 {
                format!("{}/s", format_bytes(task.speed_bytes_per_sec))
            } else {
                String::new()
            };
            let size_text = if task.total_bytes > 0 {
                format!(
                    "{} / {}",
                    format_bytes(task.downloaded_bytes),
                    format_bytes(task.total_bytes)
                )
            } else {
                format_bytes(task.downloaded_bytes)
            };
            col.child(
                v_flex()
                    .w_full()
                    .gap(px(5.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_secondary)
                            .child(
                                div()
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .child(format!("{pct:.0}% · {size_text}")),
                            )
                            .when(!speed_text.is_empty(), |r| {
                                r.child(div().text_color(palette.text_tertiary).child(speed_text))
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.0))
                            .rounded(theme.radii.pill)
                            .bg(palette.bg_hover)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(pct_f))
                                    .rounded(theme.radii.pill)
                                    .bg(palette.brand_primary),
                            ),
                    ),
            )
        })
        .when_some(err_notice, |col, msg| {
            col.child(InlineNotice::new(NoticeTone::Error, msg))
        })
        .into_any_element()
}
