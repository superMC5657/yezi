//! 客户端自更新行（`ClientUpdateRow`）：
//! 直接调用 `yezi_core::self_update`（check -> download_and_verify -> install_verified_update -> relaunch），
//! 并在异步完成后若已离开设置页（视图失活或被销毁）自动退回全局 `Toast` 提示（`client_update.ready_toast`）。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, ViewType};
use crate::theme::{NoticeTone, YeziTheme};
use gpui::{
    div, prelude::FluentBuilder as _, px, AsyncApp, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, WeakEntity, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::path::PathBuf;
use tokio::sync::watch;
use yezi_core::self_update::{
    check_for_update, current_app_version, download_and_verify, fallback_releases_url,
    install_verified_update, relaunch_current_app, InstallOutcome, PendingClientUpdate,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientUpdateStage {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading { percent: Option<u8> },
    ReadyToRestart,
    ManualInstallDeb { path: PathBuf },
    Failed { message: String },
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
}

impl ClientUpdateRow {
    pub fn new(app_store: Entity<AppStore>, _cx: &mut Context<Self>) -> Self {
        Self {
            app_store,
            stage: ClientUpdateStage::Idle,
            pending: None,
            cancel_tx: None,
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
        let app_store = self.app_store.clone();
        let weak = cx.entity().downgrade();
        self.stage = ClientUpdateStage::Checking;
        cx.notify();

        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let res = handle
                .spawn(async move { check_for_update().await })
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
                    Ok(None) => {
                        let _ = weak.update(cx, |this, cx| {
                            this.pending = None;
                            this.stage = ClientUpdateStage::UpToDate;
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::Failed {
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
        let (tx, rx) = watch::channel(false);
        self.cancel_tx = Some(tx);
        self.stage = ClientUpdateStage::Downloading { percent: Some(0) };
        cx.notify();

        let app_store = self.app_store.clone();
        let weak = cx.entity().downgrade();
        let version = update.version.clone();

        cx.spawn(async move |_, cx: &mut AsyncApp| {
            let upd_clone = update.clone();
            let dl_res = handle
                .spawn(async move {
                    let verified =
                        download_and_verify(&upd_clone, &data_dir, Some(rx), |_| {}).await?;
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
                match dl_res {
                    Ok(InstallOutcome::InstallerLaunched) => {
                        std::process::exit(0);
                    }
                    Ok(InstallOutcome::ReadyToRestart) => {
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::ReadyToRestart;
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
                    Err(err) => {
                        let msg = err.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.stage = ClientUpdateStage::Failed {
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
        let channel = yezi_core::config::get_project_config().app.channel.clone();
        let cur_ver = current_app_version();
        let checking_or_downloading = matches!(
            self.stage,
            ClientUpdateStage::Checking | ClientUpdateStage::Downloading { .. }
        );

        let status_notice: Option<(NoticeTone, String)> = match &self.stage {
            ClientUpdateStage::Idle => None,
            ClientUpdateStage::Checking => Some((
                NoticeTone::Info,
                t(locale, "client_update.checking").to_string(),
            )),
            ClientUpdateStage::UpToDate => Some((
                NoticeTone::Success,
                t(locale, "client_update.latest").to_string(),
            )),
            ClientUpdateStage::Available => self.pending.as_ref().map(|u| {
                (
                    NoticeTone::Info,
                    t_args(
                        locale,
                        "client_update.available",
                        &[("version", u.version.as_str())],
                    ),
                )
            }),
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
            ClientUpdateStage::ReadyToRestart => self.pending.as_ref().map(|u| {
                (
                    NoticeTone::Success,
                    t_args(
                        locale,
                        "client_update.ready",
                        &[("version", u.version.as_str())],
                    ),
                )
            }),
            ClientUpdateStage::ManualInstallDeb { path } => {
                let p = path.display().to_string();
                Some((
                    NoticeTone::Info,
                    t_args(
                        locale,
                        "client_update.manual_install_deb",
                        &[("path", p.as_str())],
                    ),
                ))
            }
            ClientUpdateStage::Failed { message } => Some((
                NoticeTone::Error,
                t_args(
                    locale,
                    "client_update.check_failed",
                    &[("error", message.as_str())],
                ),
            )),
        };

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
                                            .on_click(|_, _, _| {
                                                let _ = relaunch_current_app();
                                            }),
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
                                                if let Some(g) = YeziGlobal::try_global(cx) {
                                                    let _ = g
                                                        .core
                                                        .system()
                                                        .open_url(&fallback_releases_url());
                                                }
                                            }),
                                    )
                                },
                            )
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::AppEvent;
    use gpui::{AppContext as _, TestAppContext};
    use std::cell::RefCell;
    use std::rc::Rc;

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
