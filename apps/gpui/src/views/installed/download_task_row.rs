//! 在途下载 / 安装 / 仅下载任务行（`DownloadTaskRow`）。

use crate::assets::YeziIcon;
use crate::components::panel_row::PanelRowCorners as _;
use crate::components::{AppIconFrame, AppIconFrameSize, StatusTag};
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, DownloadTaskItem, DownloadTaskMode, DownloadTaskStatus, OpenModal};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::installed::manage_model::format_bytes;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Entity, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};

fn mode_label_key(mode: DownloadTaskMode) -> &'static str {
    match mode {
        DownloadTaskMode::Install => "installed.download_mode_install",
        DownloadTaskMode::Update => "installed.download_mode_update",
        DownloadTaskMode::DownloadOnly => "installed.download_mode_only",
    }
}

/// 字节已全部落地、尚未给出校验结论的在途任务处于 SHA-256「校验中」阶段。
pub fn is_verifying_phase(task: &DownloadTaskItem) -> bool {
    task.status == DownloadTaskStatus::Downloading
        && !task.is_cancelling
        && (task.last_core_state == Some(yezi_core::models::DownloadState::Verifying)
            || (task.attempt_id.is_none()
                && task.total_bytes > 0
                && task.downloaded_bytes >= task.total_bytes
                && task.verified.is_none()))
}

fn failure_text(task: &DownloadTaskItem, locale: Locale) -> (&str, bool) {
    let tampered = task.last_core_state == Some(yezi_core::models::DownloadState::Tampered);
    let fallback = if tampered {
        t(locale, "installed.download_status_tampered")
    } else {
        t(locale, "installed.download_status_failed")
    };
    let text = task
        .message
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(fallback);
    (text, tampered && text != fallback)
}

pub fn render_download_task_row(
    task: &DownloadTaskItem,
    catalog_icon: Option<&str>,
    is_first: bool,
    is_last: bool,
    app_store: Entity<AppStore>,
    locale: Locale,
    theme: &YeziTheme,
) -> AnyElement {
    let palette = &theme.palette;
    let is_downloading = task.status == DownloadTaskStatus::Downloading && !task.is_tampered();
    let is_installing = task.status == DownloadTaskStatus::Installing;
    let is_completed = task.status == DownloadTaskStatus::Completed;
    crate::frame_trace::count("build.task");
    let is_cancelled = task.status == DownloadTaskStatus::Cancelled;
    let is_error = task.status == DownloadTaskStatus::Error || task.is_tampered();
    let mut show_tampered_badge = false;

    let speed_mb = (task.speed_bytes_per_sec as f64) / (1024.0 * 1024.0);
    let summary_text = if is_downloading {
        if task.is_cancelling {
            t(locale, "installed.download_status_cancelling").to_string()
        } else if is_verifying_phase(task) {
            t(locale, "installed.download_status_verifying").to_string()
        } else if task
            .last_core_state
            .is_some_and(|state| state.is_completed())
        {
            t(
                locale,
                if task.verified == Some(true) {
                    "detail.install.hash_verified"
                } else if task.mode == DownloadTaskMode::DownloadOnly {
                    "detail.install.download_complete_saved"
                } else {
                    "detail.install.download_ready_install"
                },
            )
            .to_owned()
        } else if task.total_bytes > 0 {
            format!(
                "{} / {} · {:.1} MB/s",
                format_bytes(task.downloaded_bytes),
                format_bytes(task.total_bytes),
                speed_mb
            )
        } else if task.downloaded_bytes > 0 {
            format!(
                "{} · {:.1} MB/s",
                format_bytes(task.downloaded_bytes),
                speed_mb
            )
        } else {
            task.message
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| t(locale, "installed.download_status_preparing").to_string())
        }
    } else if is_installing {
        t(locale, "installed.download_status_installing").to_string()
    } else if is_completed {
        let key = if task.mode == DownloadTaskMode::DownloadOnly || task.attempt_id.is_none() {
            "installed.download_status_completed"
        } else {
            "installed.install_status_completed"
        };
        t(locale, key).to_string()
    } else if task.status == DownloadTaskStatus::Pending {
        t(
            locale,
            if task.last_core_state == Some(yezi_core::models::DownloadState::RestartRequired) {
                "uninstall_review.restart_required"
            } else {
                "uninstall_review.install_needs_verification"
            },
        )
        .to_owned()
    } else if is_cancelled {
        t(
            locale,
            task.cancellation_stage
                .map(DownloadTaskItem::cancellation_key)
                .unwrap_or("installed.download_status_cancelled"),
        )
        .to_owned()
    } else {
        let (text, show_badge) = failure_text(task, locale);
        show_tampered_badge = show_badge;
        text.to_owned()
    };

    let raw_icon = task
        .icon
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(catalog_icon)
        .unwrap_or("");
    let mut icon_frame = AppIconFrame::new(task.app_name.clone())
        .app_id(task.raw_app_id.clone())
        .size(AppIconFrameSize::Md);
    icon_frame = icon_frame.icon_source(raw_icon);

    let detail_id = task.raw_app_id.clone();
    let store_detail = app_store.clone();
    let title_id = detail_id.clone();
    let store_title = app_store.clone();
    let detail_label = format!("{}: {}", t(locale, "app.view_details"), task.app_name);
    let transfer_label = format!("{} {}", t(locale, "detail.install.download"), task.app_name);
    let cancel_id = task.raw_app_id.clone();
    let store_cancel = app_store.clone();
    let retry_task = task.clone();
    let store_retry = app_store.clone();
    let dismiss_id = task.app_id.clone();
    let store_dismiss = app_store.clone();
    let reveal_path = task.file_path.clone();
    let store_reveal = app_store.clone();

    let row_id = SharedString::from(format!("download-task-{}", task.app_id));

    h_flex()
        .id(row_id)
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .px(px(12.0))
        .py(px(8.0))
        .when(!is_last, |this| {
            this.border_b_1().border_color(palette.border_subtle)
        })
        .hover(|s| s.bg(palette.bg_card_hover))
        .panel_row_corners(theme, is_first, is_last)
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
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "dl-detail-{}",
                                            task.app_id
                                        )))
                                        .role(gpui::Role::Button)
                                        .aria_label(detail_label)
                                        .tab_index(0)
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            store_title.update(cx, |s, cx| {
                                                s.open_modal(
                                                    OpenModal::AppDetail {
                                                        app_id: title_id.clone(),
                                                        force_refresh: false,
                                                    },
                                                    cx,
                                                );
                                            });
                                        })
                                        .min_w(px(56.0))
                                        .truncate()
                                        .text_size(theme.typography.md)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(task.app_name.clone()),
                                )
                                .child(StatusTag::new(t(locale, mode_label_key(task.mode))))
                                .when(!task.asset_name.trim().is_empty(), |this| {
                                    this.child(
                                        div()
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_tertiary)
                                            .truncate()
                                            .child(task.asset_name.clone()),
                                    )
                                })
                                .when_some(task.verified, |this, ok| {
                                    this.child(
                                        StatusTag::new(if ok {
                                            t(locale, "installed.download_verified_badge")
                                        } else {
                                            t(locale, "installed.download_unverified_badge")
                                        })
                                        .tone(if ok {
                                            NoticeTone::Success
                                        } else {
                                            NoticeTone::Warning
                                        }),
                                    )
                                })
                                .when(show_tampered_badge, |this| {
                                    this.child(
                                        StatusTag::new(t(
                                            locale,
                                            "installed.download_status_tampered",
                                        ))
                                        .tone(NoticeTone::Error),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .min_w_0()
                                .when(
                                    is_downloading || is_installing || is_completed || is_error,
                                    |this| {
                                        this.child(render_download_status_icon(
                                            if is_error {
                                                DownloadTaskStatus::Error
                                            } else {
                                                task.status
                                            },
                                            theme,
                                        ))
                                    },
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "dl-status-{}",
                                            task.app_id
                                        )))
                                        .map(|label| {
                                            #[cfg(test)]
                                            let label =
                                                label.debug_selector(|| summary_text.clone());
                                            label
                                        })
                                        .when(is_error, |this| {
                                            crate::components::feedback::copyable_diagnostic(
                                                this,
                                                summary_text.clone(),
                                            )
                                        })
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme.typography.xs)
                                        .text_color(if is_error {
                                            palette.status_danger
                                        } else {
                                            palette.text_secondary
                                        })
                                        .child(summary_text),
                                ),
                        )
                        .when_some(
                            task.transfer_fraction().filter(|_| task.status.is_active()),
                            |this, fraction| {
                                this.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "dl-progress-{}",
                                            task.app_id
                                        )))
                                        .role(gpui::Role::ProgressIndicator)
                                        .aria_label(transfer_label)
                                        .when_some(
                                            task.accessible_transfer_percent(),
                                            |bar, value| {
                                                bar.aria_min_numeric_value(0.0)
                                                    .aria_max_numeric_value(100.0)
                                                    .aria_numeric_value(value)
                                            },
                                        )
                                        .w_full()
                                        .max_w(px(360.0))
                                        .h(px(4.0))
                                        .rounded(px(2.0))
                                        .bg(palette.border_subtle)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(fraction))
                                                .bg(palette.brand_primary),
                                        ),
                                )
                            },
                        ),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(is_downloading, |this| {
                    this.child(
                        Button::new(SharedString::from(format!("dl-cancel-{}", task.app_id)))
                            .debug_selector(|| format!("cancel-{}", task.app_id))
                            .secondary()
                            .xsmall()
                            .compact()
                            .disabled(task.is_cancelling)
                            .label(if task.is_cancelling {
                                t(locale, "installed.download_status_cancelling")
                            } else {
                                t(locale, "installed.cancel_download")
                            })
                            .tooltip(t(locale, "installed.cancel_download_tooltip"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                store_cancel.update(cx, |s, cx| {
                                    s.cancel_download(&cancel_id, cx);
                                });
                            }),
                    )
                })
                .when(is_installing, |this| {
                    this.child(
                        Button::new(SharedString::from(format!("dl-inst-{}", task.app_id)))
                            .secondary()
                            .xsmall()
                            .compact()
                            .disabled(true)
                            .label(t(locale, "installed.download_status_installing")),
                    )
                })
                .when(is_completed && reveal_path.is_some(), |this| {
                    let path = reveal_path.clone().unwrap();
                    this.child(
                        Button::new(SharedString::from(format!("dl-reveal-{}", task.app_id)))
                            .secondary()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::FolderOpen).size(px(13.0)))
                            .label(t(locale, "detail.install.open_folder"))
                            .tooltip(t(locale, "detail.install.reveal_folder_title"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                if let Some(global) = crate::app_runtime::YeziGlobal::try_global(cx)
                                {
                                    let core = std::sync::Arc::clone(&global.core);
                                    let installer = core.installer();
                                    let path = path.clone();
                                    crate::app_runtime::spawn_core_with(
                                        cx,
                                        store_reveal.downgrade(),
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
                                                    NoticeTone::Error,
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
                .when(task.status == DownloadTaskStatus::Pending, |this| {
                    let store_recheck = app_store.clone();
                    this.child(
                        Button::new(SharedString::from(format!("dl-recheck-{}", task.app_id)))
                            .debug_selector(|| "download-task-recheck".into())
                            .secondary()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::RotateCcw).size(px(12.0)))
                            .label(t(locale, "detail.install.recheck"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                store_recheck.update(cx, |s, cx| {
                                    s.refresh_installed_apps(cx);
                                });
                            }),
                    )
                })
                .when(
                    !task.is_tampered()
                        && (is_cancelled || task.status == DownloadTaskStatus::Error),
                    |this| {
                        this.child(
                            Button::new(SharedString::from(format!("dl-retry-{}", task.app_id)))
                                .debug_selector(|| "download-task-retry".into())
                                .secondary()
                                .xsmall()
                                .compact()
                                .icon(Icon::new(YeziIcon::RotateCcw).size(px(12.0)))
                                .label(t(
                                    locale,
                                    if task
                                        .package_failure
                                        .as_ref()
                                        .is_some_and(|report| report.repair_details.is_some())
                                    {
                                        "installed.view_dependency_details"
                                    } else {
                                        "installed.retry_download"
                                    },
                                ))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    store_retry.update(cx, |s, cx| {
                                        s.retry_download_task(retry_task.clone(), cx);
                                    });
                                }),
                        )
                    },
                )
                .when(!task.status.is_active(), |this| {
                    this.child(
                        Button::new(SharedString::from(format!("dl-dismiss-{}", task.app_id)))
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(13.0)))
                            .tooltip(t(locale, "installed.remove_download_record"))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                store_dismiss.update(cx, |s, cx| {
                                    s.dismiss_download_task(&dismiss_id, cx);
                                });
                            }),
                    )
                }),
        )
        .into_any_element()
}

pub fn render_download_status_icon(status: DownloadTaskStatus, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    match status {
        DownloadTaskStatus::Downloading | DownloadTaskStatus::Installing => {
            Icon::new(YeziIcon::RotateCcw)
                .size(px(11.0))
                .text_color(palette.text_secondary)
                .into_any_element()
        }
        DownloadTaskStatus::Completed => Icon::new(YeziIcon::CheckCircle2)
            .size(px(11.0))
            .text_color(palette.status_success)
            .into_any_element(),
        DownloadTaskStatus::Error => Icon::new(YeziIcon::AlertTriangle)
            .size(px(11.0))
            .text_color(palette.status_danger)
            .into_any_element(),
        _ => div().into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(downloaded: u64, total: u64, verified: Option<bool>) -> DownloadTaskItem {
        DownloadTaskItem {
            app_id: "acme/tool".to_string(),
            raw_app_id: "acme/tool".to_string(),
            app_name: "Tool".to_string(),
            icon: None,
            icon_bg: None,
            asset_name: "tool.zip".to_string(),
            requested_asset: None,
            observed_package_choice: None,
            mode: DownloadTaskMode::Install,
            status: DownloadTaskStatus::Downloading,
            downloaded_bytes: downloaded,
            total_bytes: total,
            speed_bytes_per_sec: 0,
            message: None,
            package_failure: None,
            cancellation_stage: None,
            is_cancelling: false,
            custom_install_dir: None,
            single_file_name: None,
            file_path: None,
            sha256: None,
            source_token: None,
            verified,
            last_core_state: Some(yezi_core::models::DownloadState::Downloading),
            started_at_ms: 0,
            finished_at_ms: None,
            command_finished: false,
            attempt_id: None,
        }
    }

    #[test]
    fn tamper_badge_only_accompanies_a_distinct_reason() {
        let mut item = task(100, 100, None);
        item.status = DownloadTaskStatus::Error;
        item.last_core_state = Some(yezi_core::models::DownloadState::Tampered);
        let locale = Locale::EnUs;
        let summary = t(locale, "installed.download_status_tampered");
        assert_eq!(failure_text(&item, locale), (summary, false));
        item.message = Some(summary.to_owned());
        assert_eq!(failure_text(&item, locale), (summary, false));
        item.message = Some("SHA-256 mismatch".into());
        assert_eq!(failure_text(&item, locale), ("SHA-256 mismatch", true));
    }

    #[gpui::test]
    fn keyboard_opens_existing_task_detail_without_firing_neighbor_actions(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::components::app_card::press_card_key;
        use gpui::{AppContext as _, Context, VisualTestContext, Window};
        struct Row(
            Entity<AppStore>,
            Entity<crate::modals::modal_host::ModalHost>,
        );
        impl gpui::Render for Row {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .child(render_download_task_row(
                        &task(1, 2, None),
                        None,
                        true,
                        true,
                        self.0.clone(),
                        Locale::current(cx),
                        YeziTheme::global(cx),
                    ))
                    .child(self.1.clone())
            }
        }
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            AppStore::init(cx)
        });
        let store_for_window = store.clone();
        let window = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let host = cx.new(|cx| {
                crate::modals::modal_host::ModalHost::new(store_for_window.clone(), window, cx)
            });
            let row = cx.new(|_| Row(store_for_window, host));
            gpui_component::Root::new(row, window, cx)
        });
        let mut view = VisualTestContext::from_window(window.into(), cx);
        view.update(|window, cx| window.draw(cx).clear(cx));
        press_card_key(&mut view, "tab");
        let origin = view
            .update(|window, cx| window.focused(cx))
            .expect("task name has keyboard focus");
        press_card_key(&mut view, "enter");
        cx.read(|cx| {
            assert_eq!(
                store.read(cx).navigation.top_modal(),
                Some(&OpenModal::AppDetail {
                    app_id: "acme/tool".into(),
                    force_refresh: false,
                })
            );
        });
        press_card_key(&mut view, "escape");
        cx.read(|cx| assert!(store.read(cx).navigation.top_modal().is_none()));
        assert_eq!(view.update(|window, cx| window.focused(cx)), Some(origin));
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn retry_button_preserves_the_failed_observed_appx_selection(cx: &mut gpui::TestAppContext) {
        use gpui::{AppContext as _, Context, VisualTestContext, Window};
        use yezi_core::models::{InstalledApp, VersionSource};
        const ID: &str = "acme/tool";
        const ASSET: &str = "tool-windows-x64.msix";
        struct Row(Entity<AppStore>);
        impl gpui::Render for Row {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let Some(task) = self.0.read(cx).downloads.get(ID).cloned() else {
                    return div();
                };
                div().size_full().child(render_download_task_row(
                    &task,
                    None,
                    true,
                    true,
                    self.0.clone(),
                    Locale::current(cx),
                    YeziTheme::global(cx),
                ))
            }
        }
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            AppStore::capture_install_attempts(cx);
            AppStore::init(cx)
        });
        store.update(cx, |s, cx| {
            s.library.set_installed_apps(vec![InstalledApp {
                app_id: ID.into(),
                app_name: "Tool".into(),
                version: "2.0.0.0".into(),
                version_source: VersionSource::Probed,
                installed_at: 100,
                install_method: "appx_observed".into(),
                install_scope: None,
                install_path: r"C:\WindowsApps\Tool.exe".into(),
                asset_name: String::new(),
                asset_sha256: String::new(),
                uninstall_command: None,
                icon: None,
                icon_bg: None,
            }]);
            s.update_selected_observed_package(ID, ASSET.into(), [0xab; 32], cx);
            s.fail_observed_fixture_attempt("Windows refused the first request", cx);
        });
        let original = store.read_with(cx, |s, _| s.downloads.get(ID).unwrap().clone());
        let for_view = store.clone();
        let window = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let row = cx.new(|_| Row(for_view));
            gpui_component::Root::new(row, window, cx)
        });
        let mut view = VisualTestContext::from_window(window.into(), cx);
        view.update(|window, cx| window.draw(cx).clear(cx));
        let retry = view
            .debug_bounds("download-task-retry")
            .expect("existing Retry button")
            .center();
        view.simulate_click(retry, gpui::Modifiers::none());
        view.simulate_click(retry, gpui::Modifiers::none());
        store.update(&mut view, |s, cx| {
            let token = format!("appx-choice:{}", "ab".repeat(32));
            assert_eq!(
                AppStore::captured_observed_selection(cx),
                Some((ASSET.into(), token))
            );
            let running = s.downloads.get(ID).unwrap();
            assert_ne!(running.attempt_id, original.attempt_id);
            assert_eq!(running.status, DownloadTaskStatus::Downloading);
            s.fail_observed_fixture_attempt("The observed generation changed; choose again", cx);
            s.retry_download_task(original.clone(), cx);
            assert!(
                AppStore::captured_observed_selection(cx).is_none(),
                "stale failed task tried to rerun"
            );
        });
    }

    #[test]
    fn verifying_phase_spans_full_bytes_until_verdict() {
        assert!(!is_verifying_phase(&task(512, 1024, None)));
        assert!(is_verifying_phase(&task(1024, 1024, None)));
        assert!(!is_verifying_phase(&task(1024, 1024, Some(true))));
        assert!(!is_verifying_phase(&task(0, 0, None)));
        let mut cancelling = task(1024, 1024, None);
        cancelling.is_cancelling = true;
        assert!(!is_verifying_phase(&cancelling));
    }
}
