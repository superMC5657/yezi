//! `AppDetailModal` 安装/便携/仅下载/启动/卸载控制条：实时双向绑定 `DownloadStore` 进度与取消，
//! 承载「资产 N」抽屉切换按钮与 任务进度展示（对齐 Tauri `InstallActions.tsx`）。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{
    loading_button_icon, selectable_text, selectable_text_line, skeleton_box, status_icon,
    CountBadge,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{AppDetailModal, DetailSnapshot};
use crate::stores::{
    AppStore, DownloadTaskItem, DownloadTaskMode, DownloadTaskStatus, ViewFocus, ViewType,
};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::{
    classify_asset_action, format_bytes, host_arch, host_os, AssetActionKind,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::path::PathBuf;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{DownloadState, ReleaseAsset};

/// 安装/下载控制条渲染所需的视图状态。
pub struct InstallActionsProps<'a> {
    pub primary_asset: Option<&'a ReleaseAsset>,
    pub selected_asset_name: Option<&'a str>,
    pub observed_package: Option<(&'a str, [u8; 32])>,
    pub total_assets_count: usize,
    pub show_all_assets: bool,
    pub is_loading: bool,
    pub load_error: Option<&'a str>,
}

fn os_label(os: &str, locale: Locale) -> String {
    match os.trim().to_ascii_lowercase().as_str() {
        "windows" => "Windows".to_string(),
        "macos" | "darwin" => "macOS".to_string(),
        "linux" => "Linux".to_string(),
        "android" => "Android".to_string(),
        "ios" => "iOS".to_string(),
        "all" => t(locale, "detail.install.platform_all").to_string(),
        other => other.to_string(),
    }
}

fn is_auth_expired_error(err: Option<&str>) -> bool {
    let Some(msg) = err else {
        return false;
    };
    let lower = msg.to_ascii_lowercase();
    lower.contains("401")
        || lower.contains("bad credentials")
        || lower.contains("unauthorized")
        || lower.contains("token expired")
        || lower.contains("auth expired")
}

fn render_cancel_download_button(
    theme: &YeziTheme,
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
        .h(theme.control(28.0))
        .min_w(theme.control(56.0))
        .disabled(is_cancelling)
        .label(cancel_lbl)
        .tooltip(SharedString::from(t(
            locale,
            "detail.install.cancel_download_title",
        )))
        .on_click(move |_, _, cx| {
            app_store.update(cx, |s, cx| {
                s.cancel_download(&app_id, cx);
            });
        })
}

fn render_progress_block(task: &DownloadTaskItem, locale: Locale, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    // Command receipts take precedence over any last progress frame.
    let core_state = match task.status {
        _ if task.is_tampered() => DownloadState::Tampered,
        DownloadTaskStatus::Downloading
            if task.last_core_state == Some(DownloadState::Verifying) =>
        {
            DownloadState::Verifying
        }
        DownloadTaskStatus::Downloading => task
            .last_core_state
            .filter(|state| state.is_completed())
            .unwrap_or(DownloadState::Downloading),
        DownloadTaskStatus::Installing => DownloadState::Installing,
        DownloadTaskStatus::Cancelled => DownloadState::Cancelled,
        DownloadTaskStatus::Pending => {
            if task.last_core_state == Some(DownloadState::RestartRequired) {
                DownloadState::RestartRequired
            } else {
                DownloadState::InstallNeedsVerification
            }
        }
        DownloadTaskStatus::Error => DownloadState::Error,
        DownloadTaskStatus::Completed if task.verified == Some(true) => DownloadState::Verified,
        DownloadTaskStatus::Completed => DownloadState::CompletedUnverified,
    };

    let is_download_only = task.mode == DownloadTaskMode::DownloadOnly;

    let (icon_opt, msg_text, right_text, fg_color) = match core_state {
        DownloadState::Downloading | DownloadState::Verifying => {
            let mut details = Vec::new();
            if core_state == DownloadState::Downloading && !task.is_cancelling {
                if task.total_bytes == 0 && task.downloaded_bytes > 0 {
                    details.push(format_bytes(task.downloaded_bytes));
                }
                if task.speed_bytes_per_sec > 0 {
                    details.push(format!(
                        "{:.1} MB/s",
                        task.speed_bytes_per_sec as f64 / (1024.0 * 1024.0)
                    ));
                }
            }
            let label = if task.is_cancelling {
                t(locale, "detail.install.cancelling_download").to_string()
            } else if core_state == DownloadState::Verifying {
                t(locale, "installed.download_status_verifying").to_string()
            } else if task.total_bytes == 0 && task.downloaded_bytes == 0 {
                t(locale, "installed.download_status_preparing").to_string()
            } else {
                t(locale, "detail.install.downloading").to_string()
            };
            (
                Some(YeziIcon::LoaderCircle),
                label,
                details.join(" · "),
                palette.text_secondary,
            )
        }
        DownloadState::Installing => (
            Some(YeziIcon::LoaderCircle),
            t(locale, "detail.install.installing").to_string(),
            String::new(),
            palette.text_secondary,
        ),
        DownloadState::Cancelled => (
            Some(YeziIcon::RotateCcw),
            t(
                locale,
                task.cancellation_stage
                    .map(DownloadTaskItem::cancellation_key)
                    .unwrap_or("detail.install.download_cancelled"),
            )
            .to_owned(),
            String::new(),
            palette.text_tertiary,
        ),
        DownloadState::Verified => (
            Some(YeziIcon::CheckCircle2),
            t(locale, "detail.install.hash_verified").to_string(),
            String::new(),
            palette.status_success,
        ),
        DownloadState::CompletedUnverified => {
            let key = if is_download_only {
                "detail.install.download_complete_saved"
            } else {
                "detail.install.download_ready_install"
            };
            (
                Some(YeziIcon::CheckCircle2),
                t(locale, key).to_string(),
                String::new(),
                palette.status_success,
            )
        }
        DownloadState::InstallNeedsVerification | DownloadState::RestartRequired => (
            Some(YeziIcon::Info),
            t(
                locale,
                if core_state == DownloadState::RestartRequired {
                    "uninstall_review.restart_required"
                } else {
                    "uninstall_review.install_needs_verification"
                },
            )
            .to_owned(),
            String::new(),
            palette.text_secondary,
        ),
        DownloadState::Tampered => (
            Some(YeziIcon::AlertTriangle),
            task.message
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| t(locale, "detail.install.tamper_blocked"))
                .to_string(),
            String::new(),
            palette.status_danger,
        ),
        DownloadState::Error => {
            let detail = task
                .message
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or("");
            let msg = if detail.is_empty() {
                t(locale, "detail.install.download_aborted").to_string()
            } else {
                detail.to_owned()
            };
            (
                Some(YeziIcon::AlertTriangle),
                msg,
                String::new(),
                palette.status_danger,
            )
        }
    };

    v_flex()
        .w_full()
        .mt(px(8.0))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .text_size(theme.typography.sm)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(5.0))
                        .text_color(fg_color)
                        .when_some(icon_opt, |row, ic| {
                            row.child(status_icon(ic, px(12.0), Some(fg_color)))
                        })
                        .child(
                            div()
                                .id("detail-download-status")
                                .min_w_0()
                                .map(|label| {
                                    #[cfg(test)]
                                    let label = label.debug_selector(|| msg_text.clone());
                                    label
                                })
                                .when(core_state.is_failure(), |label| {
                                    crate::components::feedback::copyable_diagnostic(
                                        label,
                                        msg_text.clone(),
                                    )
                                    .whitespace_normal()
                                })
                                .when(!core_state.is_failure(), |label| label.overflow_hidden())
                                .font_weight(FONT_WEIGHT_MEDIUM)
                                .child(if core_state.is_failure() {
                                    selectable_text("detail-download-status-text", &msg_text)
                                } else {
                                    selectable_text_line("detail-download-status-text", &msg_text)
                                }),
                        ),
                )
                .when(!right_text.is_empty(), |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .debug_selector(|| "detail-download-right".into())
                            .text_color(palette.text_tertiary)
                            .font_features(crate::components::count_badge::tabular_nums())
                            .child(
                                selectable_text("detail-download-right-text", &right_text)
                                    .whitespace_nowrap(),
                            ),
                    )
                }),
        )
        .when_some(
            task.transfer_fraction()
                .filter(|_| task.status != DownloadTaskStatus::Pending),
            |col, fraction| {
                col.child(
                    div()
                        .id("detail-download-progress")
                        .role(gpui::Role::ProgressIndicator)
                        .aria_label(format!(
                            "{} {}",
                            t(locale, "detail.install.download"),
                            task.app_name
                        ))
                        .when_some(task.accessible_transfer_percent(), |bar, value| {
                            bar.aria_min_numeric_value(0.0)
                                .aria_max_numeric_value(100.0)
                                .aria_numeric_value(value)
                        })
                        .w_full()
                        .h(px(4.0))
                        .mt(px(6.0))
                        .rounded(px(2.0))
                        .bg(palette.border_subtle)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(fraction))
                                .rounded(px(2.0))
                                .bg(palette.brand_primary),
                        ),
                )
            },
        )
        .into_any_element()
}

pub fn render_install_actions(
    snap: &DetailSnapshot,
    props: InstallActionsProps<'_>,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    let InstallActionsProps {
        primary_asset,
        selected_asset_name,
        observed_package,
        total_assets_count,
        show_all_assets,
        is_loading,
        load_error,
    } = props;
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    let key = canonical_lookup_id(&snap.id);
    let store = snap.app_store.read(cx);
    let is_installed = store.library.is_installed(&snap.id);
    let is_self_managed = store.library.is_self_managed(&snap.id);
    let can_update_here = is_installed && !is_self_managed;
    let observed = observed_package
        .map(|(name, choice)| (name.to_owned(), choice))
        .filter(|_| can_update_here);
    let explicit_update: Option<String> = if can_update_here && !is_loading && observed.is_none() {
        selected_asset_name.and_then(|sel| {
            let asset = primary_asset.filter(|a| a.name == sel)?;
            let can_update = match asset.actions {
                Some(caps) => {
                    caps.observed_package_choice.is_none()
                        && (caps.update.can_attempt() || caps.install.can_attempt())
                }
                None => classify_asset_action(asset, host_os()) != AssetActionKind::DownloadOnly,
            };
            can_update.then(|| asset.name.clone())
        })
    } else {
        None
    };
    let selected_update = observed.is_some() || explicit_update.is_some();
    let has_observed_choice = primary_asset.is_some_and(|a| {
        a.actions
            .is_some_and(|caps| caps.observed_package_choice.is_some())
    });
    let installed_primary_label = t(
        locale,
        if selected_update {
            "detail.install.update_selected_package"
        } else {
            "app.launch"
        },
    );
    let is_installing = store.library.installing_app_ids.contains(&key);
    let is_uninstalling = store.library.uninstalling_app_ids.contains(&key);
    let active_task: Option<DownloadTaskItem> = store.downloads.get(&snap.id).cloned();

    let is_task_downloading = active_task
        .as_ref()
        .is_some_and(|t| t.status == DownloadTaskStatus::Downloading);
    let can_cancel = is_task_downloading && !active_task.as_ref().is_some_and(|t| t.is_tampered());
    let is_task_installing = active_task
        .as_ref()
        .is_some_and(|t| t.status == DownloadTaskStatus::Installing);
    let is_cancelling = active_task.as_ref().is_some_and(|t| t.is_cancelling);
    let is_busy = is_installing || is_task_downloading || is_task_installing;
    let is_auth_expired = is_auth_expired_error(load_error);

    let completed_download_path: Option<PathBuf> = active_task
        .as_ref()
        .filter(|t| {
            t.mode == DownloadTaskMode::DownloadOnly
                && t.status == DownloadTaskStatus::Completed
                && primary_asset.is_some_and(|asset| {
                    use yezi_core::installer::download::source_token;
                    let origin = source_token(&snap.latest_version, asset);
                    let same_origin = t
                        .source_token
                        .as_ref()
                        .is_some_and(|token| Some(token) == origin.as_ref());
                    let claimed = asset
                        .sha256
                        .as_deref()
                        .map(str::trim)
                        .filter(|sha| !sha.is_empty());
                    t.requested_asset.as_deref().unwrap_or(&t.asset_name) == asset.name
                        && match claimed {
                            Some(sha) => {
                                t.verified == Some(true)
                                    && sha.len() == 64
                                    && sha.bytes().all(|b| b.is_ascii_hexdigit())
                                    && t.sha256
                                        .as_deref()
                                        .is_some_and(|actual| actual.eq_ignore_ascii_case(sha))
                            }
                            None => same_origin,
                        }
                })
        })
        .and_then(|t| t.file_path.clone());

    let os = host_os();
    let arch = host_arch();
    let host_os_fmt = os_label(os, locale);

    let action_kind = primary_asset
        .map(|a| classify_asset_action(a, os))
        .unwrap_or(AssetActionKind::Install);

    use yezi_core::models::ReleaseStatus;
    let release_message = match snap.release.as_ref().map(|r| r.status) {
        Some(ReleaseStatus::Unavailable) => Some("detail.install.unavailable"),
        Some(ReleaseStatus::Empty) => Some("detail.install.empty"),
        Some(ReleaseStatus::NoMatch) => Some("detail.install.no_match"),
        _ => None,
    };
    let status_text: String = if is_loading && primary_asset.is_none() {
        t(locale, "detail.install.fetching_releases").to_string()
    } else if let Some(key) = release_message {
        t(locale, key).to_string()
    } else if is_auth_expired {
        t(locale, "detail.install.credentials_expired").to_string()
    } else if primary_asset.is_none() && !is_installed && total_assets_count > 0 {
        t(locale, "detail.install.choose_asset").to_string()
    } else if primary_asset.is_none() && !is_installed {
        t(locale, "detail.install.no_matching_asset").to_string()
    } else if is_self_managed {
        t(locale, "installed.self_managed_tooltip").to_string()
    } else if is_installed {
        t(locale, "detail.install.ready").to_string()
    } else if let Some(asset) = primary_asset {
        let asset_os_fmt = os_label(&asset.os, locale);
        if selected_asset_name.is_some() {
            if action_kind == AssetActionKind::DownloadOnly {
                t_args(
                    locale,
                    "detail.install.selected_file_download_only",
                    &[("os", asset_os_fmt.as_str()), ("arch", &asset.arch)],
                )
            } else {
                t_args(
                    locale,
                    "detail.install.selected_package",
                    &[("os", asset_os_fmt.as_str()), ("arch", &asset.arch)],
                )
            }
        } else if action_kind == AssetActionKind::DownloadOnly {
            t_args(
                locale,
                "detail.install.download_version",
                &[("os", asset_os_fmt.as_str()), ("arch", &asset.arch)],
            )
        } else {
            t_args(
                locale,
                "detail.install.recommended_version",
                &[("os", host_os_fmt.as_str()), ("arch", arch)],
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
    let app_id_cancel = snap.id.clone();
    let displayed_asset = primary_asset.map(|a| a.name.clone());
    let selected_for_install = selected_asset_name.map(str::to_owned);
    let store_launch = snap.app_store.clone();
    let store_uninstall = snap.app_store.clone();
    let store_install = snap.app_store.clone();
    let store_cancel = snap.app_store.clone();
    let store_reveal = snap.app_store.downgrade();
    let store_reauth = snap.app_store.clone();
    let store_recheck = snap.app_store.clone();

    // A successful installation is represented by the live installed state,
    // not by a historical download hint (which could survive removal).
    let show_progress = active_task.as_ref().filter(|task| {
        task.status != DownloadTaskStatus::Completed || task.mode == DownloadTaskMode::DownloadOnly
    });

    h_flex()
        .w_full()
        .px(theme.space(16.0))
        .py(theme.space(12.0))
        .items_center()
        .justify_between()
        .gap(theme.space(16.0))
        .rounded(theme.radii.lg)
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.bg_card)
        .child(
            // 左侧：上行状态说明、下行资产文件名、底部内嵌进度条（与 Tauri .install-action-left 一致）
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.0))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .debug_selector(|| "detail-install-status".into())
                        .text_size(theme.typography.sm)
                        .text_color(if is_auth_expired {
                            palette.status_warning
                        } else {
                            palette.text_secondary
                        })
                        .child(selectable_text_line("detail-install-status", &status_text)),
                )
                .child(if is_loading && primary_asset.is_none() {
                    skeleton_box(px(240.0).into(), px(18.0).into(), cx).into_any_element()
                } else {
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .debug_selector(|| "detail-install-asset-name".into())
                        .text_size(theme.typography.base)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child(selectable_text_line(
                            "detail-install-asset-name",
                            &primary_name,
                        ))
                        .into_any_element()
                })
                .when_some(show_progress, |col, task| {
                    col.child(render_progress_block(task, locale, theme))
                })
                .when(
                    show_progress.is_some_and(|task| {
                        task.status == DownloadTaskStatus::Pending
                            && task.last_core_state != Some(DownloadState::RestartRequired)
                    }),
                    |col| {
                        // The installer finished but the app was not found: read
                        // the installed list again. Installing again stays available.
                        col.child(
                            h_flex().mt(px(6.0)).child(
                                Button::new("detail-recheck-install")
                                    .debug_selector(|| "detail-recheck-install".into())
                                    .secondary()
                                    .small()
                                    .h(theme.control(28.0))
                                    .label(SharedString::from(t(locale, "detail.install.recheck")))
                                    .on_click(move |_, _, cx| {
                                        store_recheck
                                            .update(cx, |s, cx| s.refresh_installed_apps(cx));
                                    }),
                            ),
                        )
                    },
                ),
        )
        .child(
            // 右侧按钮组：[资产 N] + [文件夹] + [卸载 | 启动] 或 [重登 / 下载 / 安装]
            h_flex()
                .debug_selector(|| "detail-install-actions".into())
                .flex_shrink_0()
                .items_center()
                .gap(px(6.0))
                .when(
                    total_assets_count > 1
                        || (total_assets_count > 0
                            && (primary_asset.is_none() || has_observed_choice)),
                    |row| {
                        let mut btn = Button::new("detail-toggle-all-assets")
                            .debug_selector(|| "detail-toggle-all-assets".into())
                            .secondary()
                            .small()
                            .h(theme.control(28.0))
                            .min_w(theme.control(56.0))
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
                    },
                )
                .when_some(completed_download_path.clone(), |r, path| {
                    r.child(
                        Button::new("detail-reveal-download")
                            .debug_selector(|| "detail-reveal-download".into())
                            .secondary()
                            .small()
                            .h(theme.control(28.0))
                            .min_w(theme.control(56.0))
                            .label(SharedString::from(t(
                                locale,
                                "detail.install.open_folder_btn",
                            )))
                            .tooltip(SharedString::from(t(
                                locale,
                                "detail.install.reveal_folder_title",
                            )))
                            .on_click(move |_, _, cx| {
                                if let Some(global) = YeziGlobal::try_global(cx) {
                                    let core = std::sync::Arc::clone(&global.core);
                                    let installer = core.installer();
                                    let path = path.clone();
                                    crate::app_runtime::spawn_core_with(
                                        cx,
                                        store_reveal.clone(),
                                        async move {
                                            core.blocking(move || {
                                                installer.show_file_in_folder(&path)
                                            })
                                            .await
                                        },
                                        |store, result, cx| {
                                            if let Err(error) = result {
                                                store.emit_toast(
                                                    crate::i18n::t_args(
                                                        Locale::current(cx),
                                                        "installed.open_folder_failed",
                                                        &[("error", &error.to_string())],
                                                    ),
                                                    crate::theme::NoticeTone::Error,
                                                    cx,
                                                );
                                            }
                                        },
                                    )
                                    .detach();
                                }
                            }),
                    )
                })
                .when(is_auth_expired && !is_installed, |row| {
                    let st = store_reauth.clone();
                    row.child(
                        Button::new("detail-reauth-btn")
                            .warning()
                            .small()
                            .h(theme.control(28.0))
                            .min_w(theme.control(56.0))
                            .label(SharedString::from(t(locale, "detail.install.reauth_btn")))
                            .tooltip(SharedString::from(t(locale, "detail.install.reauth_title")))
                            .on_click(move |_, _, cx| {
                                st.update(cx, |s, cx| {
                                    s.close_top_modal(cx);
                                    s.navigate_with_focus(
                                        ViewType::Settings,
                                        Some(ViewFocus::SettingsAccount),
                                        cx,
                                    );
                                });
                            }),
                    )
                })
                .when(is_installed, |row| {
                    let app_cancel = app_id_cancel.clone();
                    let st_cancel = store_cancel.clone();
                    row.when(!is_self_managed, |row| {
                        row.child(
                            Button::new("detail-uninstall-btn")
                                .debug_selector(|| "detail-uninstall-btn".into())
                                .danger()
                                .small()
                                .label(t(
                                    locale,
                                    if is_uninstalling {
                                        "detail.install.uninstalling"
                                    } else {
                                        "detail.install.uninstall_btn"
                                    },
                                ))
                                .disabled(is_uninstalling || is_busy)
                                .on_click(move |_, _, cx| {
                                    store_uninstall
                                        .update(cx, |s, cx| s.uninstall_app(&app_id_uninstall, cx))
                                }),
                        )
                        .child(
                            div()
                                .w(px(1.0))
                                .h(px(18.0))
                                .mx(px(6.0))
                                .bg(palette.border_highlight)
                                .flex_shrink_0(),
                        )
                    })
                    .when(can_cancel, |r| {
                        r.child(render_cancel_download_button(
                            theme,
                            locale,
                            is_cancelling,
                            app_cancel,
                            st_cancel,
                        ))
                    })
                    .child(
                        Button::new("detail-launch-btn")
                            .debug_selector(|| "detail-launch-btn".into())
                            .primary()
                            .small()
                            .h(theme.control(28.0))
                            .min_w(theme.control(56.0))
                            .disabled(is_uninstalling || (selected_update && is_busy))
                            .accessibility_label(installed_primary_label)
                            .when(!selected_update, |button| {
                                button.child(
                                    div()
                                        .debug_selector(|| "detail-play-glyph".into())
                                        .size(theme.space(18.0))
                                        .child(Icon::new(YeziIcon::Play).size(theme.space(18.0))),
                                )
                            })
                            .child(installed_primary_label)
                            .on_click(cx.listener(move |modal, _, _, cx| {
                                if let Some((asset, token)) = &observed {
                                    if modal.selected_observed_package()
                                        == Some((asset.as_str(), *token))
                                    {
                                        store_launch.update(cx, |s, cx| {
                                            s.update_selected_observed_package(
                                                &app_id_launch,
                                                asset.clone(),
                                                *token,
                                                modal.release_target().cloned(),
                                                cx,
                                            )
                                        });
                                    }
                                } else if let Some(asset) = &explicit_update {
                                    if modal.selected_asset_name.as_deref() == Some(asset.as_str())
                                    {
                                        store_launch.update(cx, |s, cx| {
                                            s.install_detail_asset(
                                                &app_id_launch,
                                                Some(asset.clone()),
                                                modal.release_target().cloned(),
                                                true,
                                                cx,
                                            )
                                        });
                                    }
                                } else {
                                    store_launch
                                        .update(cx, |s, cx| s.launch_app(&app_id_launch, cx));
                                }
                            })),
                    )
                })
                .when(!is_installed && !is_auth_expired, |row| {
                    let has_asset = primary_asset.is_some();
                    let app_cancel = app_id_cancel.clone();
                    let st_cancel = store_cancel.clone();
                    let has_completed_download = completed_download_path.is_some();
                    let is_unavailable = !has_asset && !is_loading;

                    let primary_label: SharedString = if is_busy {
                        if is_task_downloading {
                            t(locale, "detail.install.downloading_btn").into()
                        } else {
                            t(locale, "detail.install.installing_btn").into()
                        }
                    } else if is_loading && !has_asset {
                        t(locale, "detail.install.inspecting_version").into()
                    } else if is_unavailable && release_message.is_some() {
                        t(locale, "detail.install.install").into()
                    } else if is_unavailable {
                        t(
                            locale,
                            if total_assets_count > 0 {
                                "detail.install.choose_asset"
                            } else {
                                "detail.install.no_assets_available"
                            },
                        )
                        .into()
                    } else if has_completed_download && action_kind == AssetActionKind::DownloadOnly
                    {
                        t(locale, "detail.install.redownload").into()
                    } else {
                        match action_kind {
                            AssetActionKind::Install | AssetActionKind::Portable => {
                                t(locale, "detail.install.install").into()
                            }
                            AssetActionKind::DownloadOnly => {
                                t(locale, "detail.install.download").into()
                            }
                        }
                    };

                    let mut primary_btn = Button::new(SharedString::from(format!(
                        "detail-primary-action-{}",
                        snap.id
                    )))
                    .debug_selector(|| "detail-primary-action-btn".into())
                    .small()
                    .h(theme.control(28.0))
                    .min_w(theme.control(56.0))
                    .disabled(is_busy || is_loading || !has_asset)
                    .label(primary_label);

                    if is_loading && !has_asset {
                        primary_btn = primary_btn.secondary().icon(loading_button_icon(px(12.0)));
                    } else if is_unavailable {
                        primary_btn = primary_btn.secondary().opacity(0.6);
                    } else {
                        primary_btn = primary_btn.primary();
                    }

                    let primary_btn =
                        primary_btn.on_click(cx.listener(
                            move |this, _, _, cx| match action_kind {
                                AssetActionKind::DownloadOnly => {
                                    store_install.update(cx, |s, cx| {
                                        s.download_detail_asset(
                                            &app_id_install,
                                            displayed_asset.clone(),
                                            this.release_target().cloned(),
                                            cx,
                                        );
                                    });
                                }
                                AssetActionKind::Portable => this.open_install_location(cx),
                                AssetActionKind::Install => {
                                    store_install.update(cx, |s, cx| {
                                        s.install_detail_asset(
                                            &app_id_install,
                                            selected_for_install.clone(),
                                            this.release_target().cloned(),
                                            false,
                                            cx,
                                        );
                                    });
                                }
                            },
                        ));

                    row.when(can_cancel, |r| {
                        r.child(render_cancel_download_button(
                            theme,
                            locale,
                            is_cancelling,
                            app_cancel,
                            st_cancel,
                        ))
                    })
                    .child(primary_btn)
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    use crate::components::app_card::press_card_key;
    use crate::stores::{DownloadStore, DownloadTaskMode};
    use crate::views::installed::download_task_row::render_download_task_row;
    use gpui::{
        AppContext as _, Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext,
        Window,
    };

    struct Diagnostic {
        task: DownloadTaskItem,
        app: Entity<AppStore>,
        row: bool,
    }
    impl Render for Diagnostic {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let locale = Locale::current(cx);
            let theme = YeziTheme::global(cx);
            div().w_full().child(if self.row {
                render_download_task_row(&self.task, None, self.app.clone(), locale, theme)
            } else {
                render_progress_block(&self.task, locale, theme)
            })
        }
    }

    #[gpui::test]
    fn same_task_row_and_detail_retranslate_during_verify_after_cancel_and_reopen(
        cx: &mut TestAppContext,
    ) {
        use yezi_core::models::DownloadProgressPayload;
        use yezi_core::services::CancellationStage;
        let mut tasks = DownloadStore::new();
        let id = "acme/tool";
        let at = tasks.begin_command(
            id,
            DownloadTaskMode::Install,
            None,
            None,
            Default::default(),
            Default::default(),
        );
        tasks.apply_progress(
            &DownloadProgressPayload {
                attempt_id: Some(at),
                task_id: id.into(),
                downloaded_bytes: 8,
                total_bytes: 8,
                speed_bytes_per_sec: 0,
                state: DownloadState::Verifying,
                message: None,
                file_name: None,
            },
            Default::default(),
        );
        let (view, window) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                let app = AppStore::init(cx);
                let view = cx.new(|_| Diagnostic {
                    task: tasks.get(id).unwrap().clone(),
                    app,
                    row: true,
                });
                (view.clone(), gpui_component::Root::new(view, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        for cancelled in [false, true] {
            if cancelled {
                tasks.mark_cancelled_at_stage(id, Some(CancellationStage::Authorization));
            }
            for row in [true, false, true] {
                for locale in [Locale::EnUs, Locale::ZhCn] {
                    view.update(&mut vcx, |v, cx| {
                        v.task = tasks.get(id).unwrap().clone();
                        v.row = row;
                        Locale::set(cx, locale);
                        cx.notify();
                    });
                    vcx.update(|window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                    let key = if cancelled {
                        "toast.authorization_cancelled"
                    } else {
                        "installed.download_status_verifying"
                    };
                    let shown = t(locale, key);
                    assert!(vcx.debug_bounds(shown).is_some(), "{shown}, row={row}");
                }
            }
        }
    }

    #[gpui::test]
    fn focused_existing_diagnostic_copies_full_text_in_row_and_detail_at_large_scale(
        cx: &mut TestAppContext,
    ) {
        let path = format!("Dependency missing: /opt/{}/tool", "module/".repeat(48));
        let (view, window) =
            crate::window::test_window(cx, gpui::size(px(360.), px(560.)), |window, cx| {
                gpui_component::init(cx);
                crate::modals::init_keybindings(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                crate::theme::set_font_scale(crate::theme::FontScale::Large, Some(window), cx);
                let store = AppStore::init(cx);
                let mut ds = DownloadStore::new();
                ds.begin_command(
                    "acme/tool",
                    DownloadTaskMode::Install,
                    None,
                    None,
                    Default::default(),
                    Default::default(),
                );
                ds.mark_error("acme/tool", &path);
                let task = ds.get("acme/tool").unwrap().clone();
                let view = cx.new(|_| Diagnostic {
                    task,
                    app: store,
                    row: true,
                });
                (view.clone(), gpui_component::Root::new(view, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.simulate_resize(gpui::size(px(360.), px(560.)));
        for row in [true, false, true] {
            view.update(&mut vcx, |v, cx| {
                v.row = row;
                cx.notify();
            });
            vcx.update(|window, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("untouched".into()));
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let bounds = vcx
                .debug_bounds("installer-focused-diagnostic")
                .expect("existing status");
            assert!(
                bounds.size.width > px(0.) && bounds.left() >= px(0.) && bounds.right() <= px(361.),
                "{bounds:?}"
            );
            vcx.simulate_click(
                gpui::point(bounds.center().x, bounds.top() + px(3.)),
                Modifiers::none(),
            );
            let key = vcx.update(|_, cx| {
                if cx.platform_info().is_mac() {
                    "cmd-c"
                } else {
                    "ctrl-c"
                }
            });
            press_card_key(&mut vcx, key);
            let copied = vcx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
            assert_eq!(copied.as_deref(), Some(path.as_str()), "row={row}");
        }
    }
}
