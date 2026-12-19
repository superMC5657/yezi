//! 客户端自更新行（`ClientUpdateRow`）：
//! 通过 CoreRuntime 门面检查、下载、取消并重启客户端，
//! 下载进度经 `watch` 通道实时回传、可随时取消；安装器接管或重启时经 `cx.quit()` 正常退出。
//! 异步完成后若已离开设置页（视图失活或被销毁）自动退回全局 `Toast` 提示（`client_update.ready_toast`）。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{FeedbackState, InlineNotice};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, ViewType};
use crate::theme::{NoticeTone, YeziTheme};
use crate::views::settings::{settings_fill_button, settings_row, settings_row_label};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, AsyncApp, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window,
};
use gpui_component::{h_flex, v_flex};
use std::path::PathBuf;
use tokio::sync::watch;
use yezi_core::services::{
    ClientUpdateCheck, ClientUpdateOffer, ClientUpdateProgress, InstallOutcome, SelfUpdateError,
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

fn ready_message(locale: Locale, version: &str) -> String {
    let mut message = t_args(locale, "client_update.ready", &[("version", version)]);
    message.push_str(t(locale, "client_update.click_restart_hint"));
    message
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
    pending: Option<ClientUpdateOffer>,
    cancel_requested: bool,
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
            cancel_requested: false,
            progress_task: None,
            feedback,
            _sub: sub,
        }
    }

    fn show_feedback(&self, tone: NoticeTone, text: String, cx: &mut Context<Self>) {
        self.feedback.update(cx, |f, cx| f.show(text, tone, cx));
    }

    pub fn handle_cancel(&mut self, cx: &mut Context<Self>) {
        let core = YeziGlobal::try_global(cx).map(|global| global.core.client_update());
        if let (Some(core), Some(offer)) = (core, &self.pending) {
            self.cancel_requested = core.cancel(offer.id);
            cx.notify();
        }
    }

    pub fn is_cancel_requested(&self) -> bool {
        self.cancel_requested
    }

    fn handle_restart(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        match global.core.client_update().request_restart_on_exit() {
            Ok(()) => cx.quit(),
            Err(error) => {
                let locale = Locale::current(cx);
                self.show_feedback(
                    NoticeTone::Error,
                    t_args(
                        locale,
                        ClientUpdateFailure::Relaunch.message_key(),
                        &[("error", &error.to_string())],
                    ),
                    cx,
                );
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
        let updater = global.core.client_update();
        let app_store = self.app_store.clone();
        let weak = cx.entity().downgrade();
        self.stage = ClientUpdateStage::Checking;
        self.feedback.update(cx, |f, cx| f.clear(cx));
        cx.notify();

        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let res = handle
                .spawn(async move { updater.check().await })
                .await
                .unwrap_or_else(|e| Err(SelfUpdateError::ManifestFetch(e.to_string())));

            cx.update(|cx| {
                let locale = Locale::current(cx);
                let alive_on_settings = Self::is_row_on_settings(&weak, &app_store, cx);
                match res {
                    Ok(ClientUpdateCheck::Available(upd)) => {
                        let ver = upd.version.clone();
                        let _ = weak.update(cx, |this, cx| {
                            this.pending = Some(upd);
                            this.stage = ClientUpdateStage::Available;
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
                    Ok(ClientUpdateCheck::Ready { version }) => {
                        let msg = ready_message(locale, &version);
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::ReadyToRestart;
                            this.show_feedback(NoticeTone::Success, msg, cx);
                            cx.notify();
                        });
                    }
                    Ok(ClientUpdateCheck::Latest { .. }) => {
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
        let updater = global.core.client_update();
        if !matches!(
            self.stage,
            ClientUpdateStage::Available
                | ClientUpdateStage::Failed {
                    kind: ClientUpdateFailure::Download,
                    ..
                }
        ) {
            return;
        }
        self.cancel_requested = false;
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
            let dl_res = handle
                .spawn(async move {
                    let on_progress = move |p: ClientUpdateProgress| {
                        progress_tx.send_replace((p.downloaded, p.total));
                    };
                    updater.download_and_install(update.id, on_progress).await
                })
                .await
                .unwrap_or_else(|e| Err(SelfUpdateError::Download(e.to_string())));

            cx.update(|cx| {
                let locale = Locale::current(cx);
                let alive_on_settings = Self::is_row_on_settings(&weak, &app_store, cx);
                let _ = weak.update(cx, |this, _| {
                    this.cancel_requested = false;
                    this.progress_task = None;
                });
                match dl_res {
                    Ok(InstallOutcome::InstallerLaunched) => {
                        // 安装器已分离启动：正常退出以执行退出钩子并释放单实例锁。
                        cx.quit();
                    }
                    Ok(InstallOutcome::ReadyToRestart) => {
                        let msg = ready_message(locale, &version);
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
        let cur_ver = env!("CARGO_PKG_VERSION");

        let status_node: Option<AnyElement> = match &self.stage {
            ClientUpdateStage::Idle => None,
            ClientUpdateStage::Checking => Some(
                div()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(t(locale, "client_update.checking").to_string())
                    .into_any_element(),
            ),
            ClientUpdateStage::UpToDate | ClientUpdateStage::ReadyToRestart => None,
            ClientUpdateStage::Available if self.feedback.read(cx).feedback().is_some() => None,
            ClientUpdateStage::Available => {
                let ver = self
                    .pending
                    .as_ref()
                    .map(|u| u.version.as_str())
                    .unwrap_or("");
                let mut msg = t_args(locale, "client_update.available", &[("version", ver)]);
                let cur_text = t_args(
                    locale,
                    "client_update.current_version",
                    &[("version", cur_ver)],
                );
                msg.push_str(" (");
                msg.push_str(&cur_text);
                msg.push(')');
                if let Some(notes) = self
                    .pending
                    .as_ref()
                    .map(|u| u.notes.trim())
                    .filter(|s| !s.is_empty())
                {
                    let snippet: String = notes.chars().take(120).collect();
                    msg.push_str(" — ");
                    msg.push_str(&snippet);
                }
                Some(
                    InlineNotice::new(NoticeTone::Info, msg)
                        .icon(YeziIcon::CircleArrowUp)
                        .into_any_element(),
                )
            }
            ClientUpdateStage::Downloading { percent } => {
                let pct = percent.map(|p| format!(" ({p}%)")).unwrap_or_default();
                Some(
                    InlineNotice::new(
                        NoticeTone::Info,
                        t_args(
                            locale,
                            "client_update.downloading_package",
                            &[("percent", pct.as_str())],
                        ),
                    )
                    .icon(YeziIcon::RotateCcw)
                    .into_any_element(),
                )
            }
            ClientUpdateStage::ManualInstallDeb { path } => {
                let p = path.display().to_string();
                Some(
                    InlineNotice::new(
                        NoticeTone::Warning,
                        t_args(
                            locale,
                            "client_update.manual_install_deb",
                            &[("path", p.as_str())],
                        ),
                    )
                    .into_any_element(),
                )
            }
            ClientUpdateStage::Failed { kind, message } => {
                let msg = t_args(locale, kind.message_key(), &[("error", message.as_str())]);
                let link = div()
                    .id("client-update-releases-fallback")
                    .text_size(theme.typography.sm)
                    .text_color(palette.brand_primary)
                    .underline()
                    .cursor_pointer()
                    .on_click(|_, _, cx| {
                        if let Some(url) = YeziGlobal::try_global(cx)
                            .map(|global| global.core.client_update().releases_url())
                        {
                            crate::utils::external::open_external_url(&url, cx);
                        }
                    })
                    .child(t(locale, "client_update.open_releases_page").to_string());
                Some(
                    InlineNotice::new(NoticeTone::Error, msg)
                        .action(link)
                        .into_any_element(),
                )
            }
        };

        let status_node = status_node.or_else(|| {
            self.feedback.read(cx).feedback().map(|feedback| {
                InlineNotice::new(feedback.tone, feedback.text.clone()).into_any_element()
            })
        });

        let action_node: AnyElement = match &self.stage {
            ClientUpdateStage::Checking => settings_fill_button(
                "client-update-check-btn",
                Some(YeziIcon::RotateCcw),
                t(locale, "client_update.checking"),
                true,
                theme,
                |_, _, _| {},
            ),
            ClientUpdateStage::Available
            | ClientUpdateStage::Failed {
                kind: ClientUpdateFailure::Download,
                ..
            } => {
                let ver = self
                    .pending
                    .as_ref()
                    .map(|u| u.version.as_str())
                    .unwrap_or("");
                settings_fill_button(
                    "client-update-download-btn",
                    Some(YeziIcon::Download),
                    t_args(
                        locale,
                        "client_update.download_and_install",
                        &[("version", ver)],
                    ),
                    false,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.handle_download_and_install(cx);
                    }),
                )
            }
            ClientUpdateStage::Downloading { percent } => {
                let label = match percent {
                    Some(p) => t_args(
                        locale,
                        "client_update.downloading_percent",
                        &[("percent", p.to_string().as_str())],
                    ),
                    None => t(locale, "client_update.downloading_btn").to_string(),
                };
                let cancel_requested = self.is_cancel_requested();
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(settings_fill_button(
                        "client-update-downloading-btn",
                        Some(YeziIcon::RotateCcw),
                        label,
                        true,
                        theme,
                        |_, _, _| {},
                    ))
                    .child(settings_fill_button(
                        "client-update-cancel-btn",
                        Some(YeziIcon::X),
                        t(locale, "client_update.cancel_btn"),
                        cancel_requested,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.handle_cancel(cx);
                        }),
                    ))
                    .into_any_element()
            }
            ClientUpdateStage::ReadyToRestart => settings_fill_button(
                "client-update-restart-btn",
                Some(YeziIcon::RotateCcw),
                t(locale, "client_update.restart_btn"),
                false,
                theme,
                cx.listener(|this, _, _, cx| {
                    this.handle_restart(cx);
                }),
            ),
            ClientUpdateStage::Idle
            | ClientUpdateStage::UpToDate
            | ClientUpdateStage::ManualInstallDeb { .. }
            | ClientUpdateStage::Failed { .. } => settings_fill_button(
                "client-update-check-btn",
                Some(YeziIcon::Search),
                t(locale, "client_update.check_btn"),
                false,
                theme,
                cx.listener(|this, _, _, cx| {
                    this.handle_check(cx);
                }),
            ),
        };

        settings_row(false, theme)
            .id("settings-client-update-row")
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(settings_row_label(t(locale, "client_update.title"), theme))
                    .when_some(status_node, |this, el| this.child(el)),
            )
            .child(action_node)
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
    fn ready_notice_shows_the_installed_version_in_both_languages() {
        for locale in [Locale::ZhCn, Locale::EnUs] {
            let msg = ready_message(locale, "1.2.3");
            assert!(msg.contains("1.2.3") && !msg.contains("{{"));
            assert!(msg.ends_with(t(locale, "client_update.click_restart_hint")));
        }
    }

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
    fn cancel_without_an_active_runtime_is_not_reported_as_success(cx: &mut TestAppContext) {
        let store = cx.new(|cx| AppStore::new(cx));
        let row = cx.new(|cx| ClientUpdateRow::new(store, cx));
        row.update(cx, |r, cx| {
            r.stage = ClientUpdateStage::Downloading { percent: Some(10) };
            r.handle_cancel(cx);
        });
        assert!(!row.read_with(cx, |r, _| r.is_cancel_requested()));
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
