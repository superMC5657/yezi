//! 客户端自更新行（`ClientUpdateRow`）：
//! 直接调用 `yezi_core::self_update`（check -> download_and_verify -> install_verified_update -> relaunch），
//! 下载进度经 `watch` 通道实时回传、可随时取消；安装器接管或重启时经 `cx.quit()` 正常退出。
//! 异步完成后若已离开设置页（视图失活或被销毁）自动退回全局 `Toast` 提示（`client_update.ready_toast`）。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, ViewType};
use crate::theme::{NoticeTone, YeziTheme};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, AsyncApp, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Task, WeakEntity, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::path::PathBuf;
use tokio::sync::watch;
use yezi_core::self_update::{
    check_for_update_for_channel, current_app_version, download_and_verify, fallback_releases_url,
    install_verified_update, relaunch_current_app, ClientUpdateProgress, InstallOutcome,
    PendingClientUpdate, SelfUpdateError,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientUpdateStage {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading {
        percent: Option<u8>,
    },
    ReadyToRestart,
    ManualInstallDeb {
        path: PathBuf,
    },
    Failed {
        kind: ClientUpdateFailure,
        message: String,
    },
}

/// 失败发生的阶段，决定行内错误文案。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientUpdateFailure {
    Check,
    Download,
    Relaunch,
}

impl ClientUpdateFailure {
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Check => "client_update.check_failed",
            Self::Download => "client_update.download_failed",
            Self::Relaunch => "client_update.relaunch_failed",
        }
    }
}

/// 由已下载字节与总字节换算百分比（总量未知时为 `None`）。
pub fn progress_percent(downloaded: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|t| *t > 0)?;
    Some(((downloaded.min(total) as f64 / total as f64) * 100.0).floor() as u8)
}

/// 需常驻展示的状态提示（进行中/待处理/失败）；一次性结果（已是最新、已就绪等）走 `FeedbackState` 自动消失。
pub fn persistent_stage_notice(
    stage: &ClientUpdateStage,
    locale: Locale,
) -> Option<(NoticeTone, String)> {
    match stage {
        ClientUpdateStage::Downloading { percent } => {
            let pct = percent.map(|p| format!(" {p}%")).unwrap_or_default();
            Some((
                NoticeTone::Info,
                t_args(
                    locale,
                    "client_update.downloading_package",
                    &[("percent", pct.as_str())],
                ),
            ))
        }
        ClientUpdateStage::ManualInstallDeb { path } => {
            let p = path.display().to_string();
            Some((
                NoticeTone::Warning,
                t_args(
                    locale,
                    "client_update.manual_install_deb",
                    &[("path", p.as_str())],
                ),
            ))
        }
        ClientUpdateStage::Failed { kind, message } => Some((
            NoticeTone::Error,
            t_args(locale, kind.message_key(), &[("error", message.as_str())]),
        )),
        ClientUpdateStage::Idle
        | ClientUpdateStage::Checking
        | ClientUpdateStage::UpToDate
        | ClientUpdateStage::Available
        | ClientUpdateStage::ReadyToRestart => None,
    }
}

/// 当组件已卸载（`weak_row` 无法 upgrade）或用户已切离 `Settings` 视图时，改用全局 `Toast` 汇报重要结果。
pub fn dispatch_client_update_toast_if_left(
    row_alive_and_on_settings: bool,
    app_store: &Entity<AppStore>,
    tone: NoticeTone,
    message: String,
    cx: &mut gpui::App,
) -> bool {
    if row_alive_and_on_settings {
        return false;
    }
    app_store.update(cx, |s, cx| {
        s.emit_toast(message, tone, cx);
    });
    true
}

pub struct ClientUpdateRow {
    app_store: Entity<AppStore>,
    stage: ClientUpdateStage,
    pending: Option<PendingClientUpdate>,
    cancel_tx: Option<watch::Sender<bool>>,
    progress_task: Option<Task<()>>,
    feedback: Entity<FeedbackState>,
    _sub: Subscription,
}

impl ClientUpdateRow {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let feedback = cx.new(|_| FeedbackState::new());
        let sub = cx.observe(&feedback, |_, _, cx| cx.notify());
        Self {
            app_store,
            stage: ClientUpdateStage::Idle,
            pending: None,
            cancel_tx: None,
            progress_task: None,
            feedback,
            _sub: sub,
        }
    }

    fn show_feedback(&self, tone: NoticeTone, text: String, cx: &mut Context<Self>) {
        self.feedback.update(cx, |f, cx| f.show(text, tone, cx));
    }

    /// 取消在途下载：经 `cancel_tx` 通知 core 中止并清理临时文件，结果在下载任务收尾时回落。
    pub fn handle_cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(tx) = self.cancel_tx.as_ref() {
            tx.send_replace(true);
            cx.notify();
        }
    }

    pub fn is_cancel_requested(&self) -> bool {
        self.cancel_tx.as_ref().is_some_and(|tx| *tx.borrow())
    }

    fn handle_restart(&mut self, cx: &mut Context<Self>) {
        match relaunch_current_app() {
            Ok(()) => cx.quit(),
            Err(err) => {
                self.stage = ClientUpdateStage::Failed {
                    kind: ClientUpdateFailure::Relaunch,
                    message: err.to_string(),
                };
                cx.notify();
            }
        }
    }

    pub fn stage(&self) -> &ClientUpdateStage {
        &self.stage
    }

    fn is_row_on_settings(
        weak: &WeakEntity<Self>,
        app_store: &Entity<AppStore>,
        cx: &gpui::App,
    ) -> bool {
        weak.upgrade().is_some() && app_store.read(cx).navigation.current_view == ViewType::Settings
    }

    pub fn handle_check(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.stage,
            ClientUpdateStage::Checking | ClientUpdateStage::Downloading { .. }
        ) {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let handle = global.tokio.handle().clone();
        let channel = global.core.channel.clone();
        let app_store = self.app_store.clone();
        let weak = cx.entity().downgrade();
        self.stage = ClientUpdateStage::Checking;
        self.feedback.update(cx, |f, cx| f.clear(cx));
        cx.notify();

        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let res = handle
                .spawn(async move { check_for_update_for_channel(&channel).await })
                .await
                .unwrap_or_else(|e| {
                    Err(yezi_core::self_update::SelfUpdateError::ManifestFetch(
                        e.to_string(),
                    ))
                });

            cx.update(|cx| {
                let locale = Locale::current(cx);
                let alive_on_settings = Self::is_row_on_settings(&weak, &app_store, cx);
                match res {
                    Ok(Some(upd)) => {
                        let ver = upd.version.clone();
                        let msg = t_args(
                            locale,
                            "client_update.available",
                            &[("version", ver.as_str())],
                        );
                        let _ = weak.update(cx, |this, cx| {
                            this.pending = Some(upd);
                            this.stage = ClientUpdateStage::Available;
                            this.show_feedback(NoticeTone::Info, msg, cx);
                            cx.notify();
                        });
                        if !alive_on_settings {
                            dispatch_client_update_toast_if_left(
                                false,
                                &app_store,
                                NoticeTone::Info,
                                t_args(
                                    locale,
                                    "client_update.available",
                                    &[("version", ver.as_str())],
                                ),
                                cx,
                            );
                        }
                    }
                    Ok(None) => {
                        let msg = t(locale, "client_update.latest").to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.pending = None;
                            this.stage = ClientUpdateStage::UpToDate;
                            this.show_feedback(NoticeTone::Success, msg, cx);
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::Failed {
                                kind: ClientUpdateFailure::Check,
                                message: msg.clone(),
                            };
                            cx.notify();
                        });
                        if !alive_on_settings {
                            dispatch_client_update_toast_if_left(
                                false,
                                &app_store,
                                NoticeTone::Error,
                                t_args(
                                    locale,
                                    "client_update.check_failed",
                                    &[("error", msg.as_str())],
                                ),
                                cx,
                            );
                        }
                    }
                }
            });
        })
        .detach();
    }

    pub fn handle_download_and_install(&mut self, cx: &mut Context<Self>) {
        let Some(update) = self.pending.clone() else {
            return;
        };
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let handle = global.tokio.handle().clone();
        let data_dir = global.core.paths.data_dir.clone();
        let download_dir = {
            let s = self
                .app_store
                .read(cx)
                .library
                .settings
                .download_dir
                .clone();
            if s.trim().is_empty() {
                None
            } else {
                Some(PathBuf::from(s))
            }
        };
        if matches!(self.stage, ClientUpdateStage::Downloading { .. }) {
            return;
        }
        let (tx, rx) = watch::channel(false);
        self.cancel_tx = Some(tx);
        self.stage = ClientUpdateStage::Downloading { percent: Some(0) };
        self.feedback.update(cx, |f, cx| f.clear(cx));

        // 进度帧经 watch 通道回到 UI；发送端随下载任务结束而释放，循环自然退出。
        let (progress_tx, mut progress_rx) = watch::channel::<(u64, Option<u64>)>((0, None));
        self.progress_task = Some(cx.spawn(
            async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                while progress_rx.changed().await.is_ok() {
                    let (downloaded, total) = *progress_rx.borrow_and_update();
                    let next = progress_percent(downloaded, total);
                    let alive = this.update(cx, |this, cx| {
                        if let ClientUpdateStage::Downloading { percent } = &mut this.stage {
                            if *percent != next {
                                *percent = next;
                                cx.notify();
                            }
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            },
        ));
        cx.notify();

        let app_store = self.app_store.clone();
        let weak = cx.entity().downgrade();
        let version = update.version.clone();

        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let upd_clone = update.clone();
            let dl_res = handle
                .spawn(async move {
                    let on_progress = move |p: ClientUpdateProgress| {
                        progress_tx.send_replace((p.downloaded, p.total));
                    };
                    let verified =
                        download_and_verify(&upd_clone, &data_dir, Some(rx), on_progress).await?;
                    install_verified_update(&verified, download_dir.as_deref())
                })
                .await
                .unwrap_or_else(|e| {
                    Err(yezi_core::self_update::SelfUpdateError::Download(
                        e.to_string(),
                    ))
                });

            cx.update(|cx| {
                let locale = Locale::current(cx);
                let alive_on_settings = Self::is_row_on_settings(&weak, &app_store, cx);
                let _ = weak.update(cx, |this, _| {
                    this.cancel_tx = None;
                    this.progress_task = None;
                });
                match dl_res {
                    Ok(InstallOutcome::InstallerLaunched) => {
                        // 安装器已分离启动：正常退出以执行退出钩子并释放单实例锁。
                        cx.quit();
                    }
                    Ok(InstallOutcome::ReadyToRestart) => {
                        let msg = t_args(
                            locale,
                            "client_update.ready",
                            &[("version", version.as_str())],
                        );
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::ReadyToRestart;
                            this.show_feedback(NoticeTone::Success, msg, cx);
                            cx.notify();
                        });
                        dispatch_client_update_toast_if_left(
                            alive_on_settings,
                            &app_store,
                            NoticeTone::Success,
                            t_args(
                                locale,
                                "client_update.ready_toast",
                                &[("version", version.as_str())],
                            ),
                            cx,
                        );
                    }
                    Ok(InstallOutcome::ManualInstallRequired(path)) => {
                        let p_str = path.display().to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::ManualInstallDeb { path };
                            cx.notify();
                        });
                        dispatch_client_update_toast_if_left(
                            alive_on_settings,
                            &app_store,
                            NoticeTone::Info,
                            t_args(
                                locale,
                                "client_update.manual_install_deb",
                                &[("path", p_str.as_str())],
                            ),
                            cx,
                        );
                    }
                    Err(SelfUpdateError::Cancelled) => {
                        let msg = t(locale, "client_update.cancelled").to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::Available;
                            this.show_feedback(NoticeTone::Info, msg, cx);
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::Failed {
                                kind: ClientUpdateFailure::Download,
                                message: msg.clone(),
                            };
                            cx.notify();
                        });
                        dispatch_client_update_toast_if_left(
                            alive_on_settings,
                            &app_store,
                            NoticeTone::Error,
                            t_args(
                                locale,
                                "client_update.download_failed",
                                &[("error", msg.as_str())],
                            ),
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }
}

impl Render for ClientUpdateRow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let channel = YeziGlobal::try_global(cx)
            .map(|g| g.core.channel.clone())
            .unwrap_or_else(|| yezi_core::config::get_project_config().app.channel.clone());
        let cur_ver = current_app_version();
        let checking_or_downloading = matches!(
            self.stage,
            ClientUpdateStage::Checking | ClientUpdateStage::Downloading { .. }
        );

        let status_notice = persistent_stage_notice(&self.stage, locale);
        let feedback = self.feedback.read(cx).feedback().cloned();
        let is_downloading = matches!(self.stage, ClientUpdateStage::Downloading { .. });
        let cancel_requested = self.is_cancel_requested();

        v_flex()
            .id("settings-client-update-row")
            .w_full()
            .py(px(8.0))
            .gap(px(8.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "client_update.title").to_string()),
                            )
                            .child(StatusTag::new(t_args(
                                locale,
                                "client_update.current_version",
                                &[("version", cur_ver)],
                            )))
                            .child(StatusTag::new(t_args(
                                locale,
                                "client_update.channel_label",
                                &[("channel", channel.as_str())],
                            ))),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .when_some(
                                self.pending.as_ref().map(|u| u.version.clone()),
                                |this, ver| {
                                    this.when(
                                        matches!(self.stage, ClientUpdateStage::Available),
                                        |b| {
                                            b.child(
                                                Button::new("client-update-download-btn")
                                                    .primary()
                                                    .xsmall()
                                                    .compact()
                                                    .label(t_args(
                                                        locale,
                                                        "client_update.download_and_install",
                                                        &[("version", ver.as_str())],
                                                    ))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.handle_download_and_install(cx);
                                                    })),
                                            )
                                        },
                                    )
                                },
                            )
                            .when(
                                matches!(self.stage, ClientUpdateStage::ReadyToRestart),
                                |this| {
                                    this.child(
                                        Button::new("client-update-restart-btn")
                                            .primary()
                                            .xsmall()
                                            .compact()
                                            .label(t(locale, "client_update.restart_btn"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.handle_restart(cx);
                                            })),
                                    )
                                },
                            )
                            .when(
                                matches!(self.stage, ClientUpdateStage::Failed { .. }),
                                |this| {
                                    this.child(
                                        Button::new("client-update-releases-fallback")
                                            .ghost()
                                            .xsmall()
                                            .compact()
                                            .icon(Icon::new(YeziIcon::ExternalLink).size(px(12.0)))
                                            .label(t(locale, "client_update.open_releases_page"))
                                            .on_click(|_, _, cx| {
                                                crate::utils::external::open_external_url(
                                                    &fallback_releases_url(),
                                                    cx,
                                                );
                                            }),
                                    )
                                },
                            )
                            .when(is_downloading, |this| {
                                this.child(
                                    Button::new("client-update-cancel-btn")
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .disabled(cancel_requested)
                                        .icon(Icon::new(YeziIcon::X).size(px(12.0)))
                                        .label(t(locale, "client_update.cancel_btn"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.handle_cancel(cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("client-update-check-btn")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .disabled(checking_or_downloading)
                                    .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
                                    .label(if matches!(self.stage, ClientUpdateStage::Checking) {
                                        t(locale, "client_update.checking")
                                    } else {
                                        t(locale, "client_update.check_btn")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_check(cx);
                                    })),
                            ),
                    ),
            )
            .when_some(status_notice, |this, (tone, msg)| {
                this.child(InlineNotice::new(tone, msg))
            })
            .when_some(feedback, |this, entry| {
                this.child(InlineNotice::new(entry.tone, entry.text))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::AppEvent;
    use gpui::TestAppContext;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn progress_percent_handles_unknown_and_overflowing_totals() {
        assert_eq!(progress_percent(0, None), None);
        assert_eq!(progress_percent(10, Some(0)), None);
        assert_eq!(progress_percent(512, Some(1024)), Some(50));
        assert_eq!(progress_percent(2048, Some(1024)), Some(100));
    }

    #[test]
    fn stage_notices_use_phase_specific_failure_copy_and_skip_one_shot_results() {
        let download_fail = ClientUpdateStage::Failed {
            kind: ClientUpdateFailure::Download,
            message: "boom".to_string(),
        };
        assert_eq!(
            persistent_stage_notice(&download_fail, Locale::ZhCn),
            Some((
                NoticeTone::Error,
                t_args(
                    Locale::ZhCn,
                    "client_update.download_failed",
                    &[("error", "boom")]
                )
            ))
        );
        assert!(persistent_stage_notice(&ClientUpdateStage::UpToDate, Locale::ZhCn).is_none());
        assert!(
            persistent_stage_notice(&ClientUpdateStage::ReadyToRestart, Locale::ZhCn).is_none()
        );
        assert!(persistent_stage_notice(
            &ClientUpdateStage::Downloading { percent: Some(42) },
            Locale::ZhCn
        )
        .is_some_and(|(_, msg)| msg.contains("42%")));
    }

    #[gpui::test]
    fn cancel_button_signals_cancel_tx(cx: &mut TestAppContext) {
        let store = cx.new(|cx| AppStore::new(cx));
        let row = cx.new(|cx| ClientUpdateRow::new(store, cx));
        let rx = row.update(cx, |r, cx| {
            let (tx, rx) = watch::channel(false);
            r.cancel_tx = Some(tx);
            r.stage = ClientUpdateStage::Downloading { percent: Some(10) };
            r.handle_cancel(cx);
            rx
        });
        assert!(*rx.borrow());
        assert!(row.read_with(cx, |r, _| r.is_cancel_requested()));
    }

    #[gpui::test]
    fn client_update_emits_toast_when_user_left_settings_page(cx: &mut TestAppContext) {
        let store = cx.new(|cx| AppStore::new(cx));
        let toasts: Rc<RefCell<Vec<(NoticeTone, String)>>> = Rc::new(RefCell::new(Vec::new()));
        let toasts_ref = Rc::clone(&toasts);

        cx.update(|cx| {
            cx.subscribe(&store, move |_, ev, _| {
                if let AppEvent::Toast(spec) = ev {
                    toasts_ref
                        .borrow_mut()
                        .push((spec.tone, spec.text.to_string()));
                }
            })
            .detach();
        });

        let fired = cx.update(|cx| {
            dispatch_client_update_toast_if_left(
                false,
                &store,
                NoticeTone::Success,
                "新版本 v2.0.0 已就绪，重启生效".to_string(),
                cx,
            )
        });
        assert!(fired);
        assert_eq!(toasts.borrow().len(), 1);
        assert_eq!(toasts.borrow()[0].0, NoticeTone::Success);

        let suppressed = cx.update(|cx| {
            dispatch_client_update_toast_if_left(
                true,
                &store,
                NoticeTone::Success,
                "inline only".to_string(),
                cx,
            )
        });
        assert!(!suppressed);
        assert_eq!(toasts.borrow().len(), 1);
    }
}
