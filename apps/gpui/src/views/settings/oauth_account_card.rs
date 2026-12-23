//! GitHub OAuth 账号管理卡片（`OAuthAccountCard`）：
//! 1. 完整 Device Flow 状态机（`DeviceFlowState`: Idle / Starting / Authorizing / Error，授权成功后回到 Idle 并读取已登录账号）；
//! 2. 取消授权或组件卸载（`Drop`）立即递增 `poll_gen` 并撤销 `poll_task`，零轮询泄漏；
//! 3. 已授权态渲染登录态头像/用户名、Token 失效提醒、Scope 权限不足提醒与退出按钮。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{CachedAvatar, InlineNotice, StatusBanner};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::external::try_open_external_url;
use crate::views::settings::{
    settings_col_row, settings_fill_button, settings_fill_button_ext, settings_row_label,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AsyncApp, ClipboardItem, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Task, Window,
};
use gpui_component::{h_flex, v_flex, Icon};
use std::sync::Arc;
use std::time::{Duration, Instant};
use yezi_core::models::{DevicePollResult, HostQuotaEvent};
use yezi_core::oauth::{DeviceStartResult, OAuthUser};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceFlowState {
    Idle,
    Starting,
    Authorizing {
        device_code: String,
        user_code: String,
        verification_uri: String,
        interval_secs: u64,
        /// 设备码到期时刻（来自 `expires_in`）；到期后停止轮询并提示超时。
        expires_at: Option<Instant>,
    },
    Error {
        message: String,
    },
}

pub fn format_quota_line(quota: &HostQuotaEvent, locale: Locale) -> Option<String> {
    let rem = quota.rate_limit_remaining?;
    let limit = quota.rate_limit_limit?;
    let rem_s = rem.to_string();
    let lim_s = limit.to_string();
    let base = t_args(
        locale,
        "settings.quota_remaining",
        &[("remaining", rem_s.as_str()), ("limit", lim_s.as_str())],
    );
    if let Some(reset_ts) = quota.rate_limit_reset {
        let now_s = crate::utils::time::now_epoch_secs();
        let diff_mins = ((reset_ts - now_s) / 60).max(0);
        let suffix = if diff_mins <= 1 {
            t(locale, "settings.quota_reset_soon").to_string()
        } else {
            let m_str = diff_mins.to_string();
            t_args(
                locale,
                "settings.quota_reset_in",
                &[("minutes", m_str.as_str())],
            )
        };
        Some(format!("{base} · {suffix}"))
    } else {
        Some(base)
    }
}

fn next_poll_interval(interval_secs: u64, increment: Option<u64>) -> u64 {
    interval_secs
        .max(5)
        .saturating_add(increment.unwrap_or_default())
}

/// 设备码是否已过期（未提供 `expires_in` 时永不过期）。
pub fn device_code_expired(expires_at: Option<Instant>, now: Instant) -> bool {
    expires_at.is_some_and(|deadline| now >= deadline)
}

/// 按宿主排序的全部托管源配额行（`host: 剩余/上限 · 重置`）。
pub fn format_all_quota_lines(
    quotas: &std::collections::HashMap<String, HostQuotaEvent>,
    locale: Locale,
) -> Vec<(String, String)> {
    let mut hosts: Vec<&String> = quotas.keys().collect();
    hosts.sort();
    hosts
        .into_iter()
        .filter_map(|host| {
            use yezi_core::models::QuotaResource;
            let quota = quotas.get(host)?;
            let line = format_quota_line(quota, locale)?;
            let label = match quota.resource {
                QuotaResource::Core if quota.host == "github.com" => {
                    "github.com · REST Core".into()
                }
                QuotaResource::Core => quota.host.clone(),
                QuotaResource::Search => format!("{} · REST Search", quota.host),
                QuotaResource::Graphql => format!("{} · GraphQL", quota.host),
            };
            Some((label, line))
        })
        .collect()
}

pub fn select_scope_alert(user: &OAuthUser, locale: Locale) -> Option<String> {
    match (user.has_list_scope, user.has_org_scope) {
        (false, false) => Some(t(locale, "oauth.both_scopes_alert_desc").to_string()),
        (false, true) => Some(t(locale, "oauth.scope_alert_desc").to_string()),
        (true, false) => Some(t(locale, "oauth.org_scope_alert_desc").to_string()),
        (true, true) => None,
    }
}

pub struct OAuthAccountCard {
    app_store: Entity<AppStore>,
    flow: DeviceFlowState,
    poll_gen: u64,
    poll_task: Option<Task<()>>,
    open_task: Option<Task<()>>,
    copied_code: bool,
    open_failed: bool,
    logging_out: bool,
}

impl Drop for OAuthAccountCard {
    fn drop(&mut self) {
        self.poll_gen = self.poll_gen.wrapping_add(1);
        self.poll_task = None;
    }
}

impl OAuthAccountCard {
    pub fn new(app_store: Entity<AppStore>, _cx: &mut Context<Self>) -> Self {
        Self {
            app_store,
            flow: DeviceFlowState::Idle,
            poll_gen: 0,
            poll_task: None,
            open_task: None,
            copied_code: false,
            open_failed: false,
            logging_out: false,
        }
    }

    pub fn flow_state(&self) -> &DeviceFlowState {
        &self.flow
    }

    pub fn active_poll_gen(&self) -> u64 {
        self.poll_gen
    }

    pub fn start_login(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.flow,
            DeviceFlowState::Starting | DeviceFlowState::Authorizing { .. }
        ) {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.cancel_polling();
        let generation = self.poll_gen;
        self.flow = DeviceFlowState::Starting;
        cx.notify();

        spawn_core(
            cx,
            async move { core.oauth().oauth_device_start().await },
            move |this, res, cx| {
                if this.poll_gen != generation {
                    return;
                }
                match res {
                    Ok(session) => this.begin_authorization(session, try_open_external_url, cx),
                    Err(err) => {
                        let msg = err.to_string();
                        this.flow = DeviceFlowState::Error {
                            message: t_args(
                                Locale::current(cx),
                                "oauth.login_failed",
                                &[("error", msg.as_str())],
                            ),
                        };
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    fn begin_authorization(
        &mut self,
        session: DeviceStartResult,
        open: impl FnOnce(&str, &gpui::App) -> Task<bool>,
        cx: &mut Context<Self>,
    ) {
        let interval_secs = session.interval.max(5);
        self.flow = DeviceFlowState::Authorizing {
            device_code: session.device_code.clone(),
            user_code: session.user_code,
            verification_uri: session.verification_uri,
            interval_secs,
            expires_at: (session.expires_in > 0)
                .then(|| Instant::now() + Duration::from_secs(session.expires_in)),
        };
        self.schedule_next_poll(session.device_code, interval_secs, 0, cx);
        self.open_authorization(open, cx);
    }

    fn open_authorization(
        &mut self,
        open: impl FnOnce(&str, &gpui::App) -> Task<bool>,
        cx: &mut Context<Self>,
    ) {
        if let DeviceFlowState::Authorizing {
            verification_uri, ..
        } = &self.flow
        {
            let result = open(verification_uri, cx);
            self.open_failed = false;
            self.open_task = Some(cx.spawn(async move |card, cx| {
                if !result.await {
                    let _ = card.update(cx, |card, cx| {
                        if matches!(card.flow, DeviceFlowState::Authorizing { .. }) {
                            card.open_failed = true;
                            cx.notify();
                        }
                    });
                }
            }));
            cx.notify();
        }
    }

    pub fn cancel_polling(&mut self) {
        self.open_task = None;
        self.open_failed = false;
        self.poll_gen = self.poll_gen.wrapping_add(1);
        self.poll_task = None;
        if !matches!(self.flow, DeviceFlowState::Idle) {
            self.flow = DeviceFlowState::Idle;
        }
        self.copied_code = false;
    }

    fn poll_active(
        &mut self,
        generation: u64,
        receipt: Option<&DevicePollResult>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.poll_gen != generation {
            return false;
        }
        let DeviceFlowState::Authorizing { expires_at, .. } = &self.flow else {
            return false;
        };
        // Core 先保存会话，再执行其他收尾工作；晚收到的已授权回执仍有效。
        let committed = receipt.is_some_and(|result| result.status == "authorized");
        if !committed && device_code_expired(*expires_at, Instant::now()) {
            self.flow = DeviceFlowState::Error {
                message: t(Locale::current(cx), "oauth.poll_timeout").to_string(),
            };
            cx.notify();
            return false;
        }
        true
    }

    fn schedule_next_poll(
        &mut self,
        device_code: String,
        interval_secs: u64,
        network_retries: u32,
        cx: &mut Context<Self>,
    ) {
        let gen = self.poll_gen;
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let handle = global.tokio.handle().clone();
        let core = Arc::clone(&global.core);

        let mut delay = Duration::from_secs(interval_secs.max(5));
        if let DeviceFlowState::Authorizing {
            expires_at: Some(deadline),
            ..
        } = &self.flow
        {
            delay = delay.min(deadline.saturating_duration_since(Instant::now()));
        }
        self.poll_task = Some(cx.spawn(async move |this, cx: &mut AsyncApp| {
            // 等待归卡片任务所有；取消时不留下独立的 Tokio 定时任务。
            cx.background_executor().timer(delay).await;
            if !this
                .update(cx, |this, cx| this.poll_active(gen, None, cx))
                .unwrap_or(false)
            {
                return;
            }
            let res = handle
                .spawn(async move { core.oauth().oauth_device_poll(&device_code).await })
                .await;

            let _ = this.update(cx, |this, cx| {
                let receipt = res.as_ref().ok().and_then(|outcome| outcome.as_ref().ok());
                if !this.poll_active(gen, receipt, cx) {
                    return;
                }
                let locale = Locale::current(cx);
                let poll_res = match res {
                    Ok(inner) => inner,
                    Err(join_err) => {
                        this.flow = DeviceFlowState::Error {
                            message: join_err.to_string(),
                        };
                        cx.notify();
                        return;
                    }
                };
                match poll_res {
                    Ok(outcome) => match outcome.status.as_str() {
                        "authorized" => {
                            this.poll_task = None;
                            this.flow = DeviceFlowState::Idle;
                            let msg = t(locale, "oauth.login_success");
                            this.app_store.update(cx, |s, cx| {
                                s.trigger_app_event(AppEvent::OAuthChanged, cx);
                                s.emit_toast(msg, NoticeTone::Success, cx);
                            });
                            cx.notify();
                        }
                        "pending" => {
                            if let DeviceFlowState::Authorizing {
                                device_code,
                                interval_secs,
                                ..
                            } = &mut this.flow
                            {
                                *interval_secs = next_poll_interval(
                                    *interval_secs,
                                    outcome.retry_after_increment_secs,
                                );
                                let (code, next_iv) = (device_code.clone(), *interval_secs);
                                this.schedule_next_poll(code, next_iv, 0, cx);
                            }
                        }
                        "expired" | "expired_token" => {
                            this.flow = DeviceFlowState::Error {
                                message: t(locale, "oauth.poll_expired").to_string(),
                            };
                            cx.notify();
                        }
                        "denied" | "access_denied" => {
                            this.flow = DeviceFlowState::Error {
                                message: t(locale, "oauth.poll_denied").to_string(),
                            };
                            cx.notify();
                        }
                        _ => {
                            this.flow = DeviceFlowState::Error {
                                message: outcome
                                    .message
                                    .unwrap_or_else(|| t(locale, "oauth.poll_error").to_string()),
                            };
                            cx.notify();
                        }
                    },
                    Err(err) => {
                        if network_retries < 3 {
                            if let DeviceFlowState::Authorizing {
                                device_code,
                                interval_secs,
                                ..
                            } = this.flow.clone()
                            {
                                this.schedule_next_poll(
                                    device_code,
                                    interval_secs,
                                    network_retries + 1,
                                    cx,
                                );
                            }
                        } else {
                            let msg = err.to_string();
                            this.flow = DeviceFlowState::Error {
                                message: t_args(
                                    locale,
                                    "oauth.invoke_error",
                                    &[("error", msg.as_str())],
                                ),
                            };
                            cx.notify();
                        }
                    }
                }
            });
        }));
    }

    fn handle_logout(&mut self, cx: &mut Context<Self>) {
        if self.logging_out {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.cancel_polling();
        self.logging_out = true;
        cx.notify();

        spawn_core(
            cx,
            async move { core.oauth().oauth_logout().await },
            |this, res, cx| {
                this.logging_out = false;
                if let Err(err) = res {
                    let msg = err.to_string();
                    this.flow = DeviceFlowState::Error {
                        message: t_args(
                            Locale::current(cx),
                            "oauth.logout_failed",
                            &[("error", msg.as_str())],
                        ),
                    };
                } else {
                    this.app_store.update(cx, |s, cx| {
                        s.library.oauth_user = None;
                        s.starred_session.note_login(None);
                        s.trigger_app_event(AppEvent::OAuthChanged, cx);
                    });
                }
                cx.notify();
            },
        )
        .detach();
    }
}

impl Render for OAuthAccountCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let oauth_user = self.app_store.read(cx).library.oauth_user.clone();
        let starting = matches!(self.flow, DeviceFlowState::Starting);
        let auth_active = matches!(self.flow, DeviceFlowState::Authorizing { .. });

        settings_col_row(false, 12.0, theme)
            .id("settings-oauth-account-card")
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
                            .gap(px(6.0))
                            .child(
                                Icon::new(YeziIcon::ForgeGithub)
                                    .size(px(16.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(settings_row_label(t(locale, "oauth.title"), theme)),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(8.0))
                            .when_some(oauth_user.clone(), |this, user| {
                                let login_text = if user.is_expired {
                                    format!("{} {}", user.login, t(locale, "oauth.expired_tag"))
                                } else {
                                    user.login.clone()
                                };
                                this.child(
                                    div()
                                        .relative()
                                        .flex_shrink_0()
                                        .child(
                                            CachedAvatar::new(user.login.clone(), px(28.0))
                                                .maybe_src_url(Some(&user.avatar_url))
                                                .dimmed(user.is_expired),
                                        )
                                        .when(user.is_expired, |av| {
                                            av.child(
                                                div()
                                                    .absolute()
                                                    .right(px(-2.0))
                                                    .bottom(px(-2.0))
                                                    .w(px(8.0))
                                                    .h(px(8.0))
                                                    .rounded_full()
                                                    .bg(palette.status_warning)
                                                    .border_2()
                                                    .border_color(palette.bg_canvas),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(theme.typography.base)
                                        .font_weight(FONT_WEIGHT_MEDIUM)
                                        .text_color(if user.is_expired {
                                            palette.status_warning
                                        } else {
                                            palette.text_primary
                                        })
                                        .child(login_text),
                                )
                                .when(user.is_expired, |b| {
                                    b.child(settings_fill_button(
                                        "oauth-relogin-btn",
                                        Some(YeziIcon::LogIn),
                                        t(locale, "oauth.relogin"),
                                        starting,
                                        theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.start_login(cx);
                                        }),
                                    ))
                                })
                                .child(settings_fill_button(
                                    "oauth-logout-btn",
                                    Some(YeziIcon::LogOut),
                                    t(locale, "oauth.logout"),
                                    self.logging_out,
                                    theme,
                                    cx.listener(|this, _, _, cx| {
                                        this.handle_logout(cx);
                                    }),
                                ))
                            })
                            .when(oauth_user.is_none() && !auth_active, |this| {
                                this.child(settings_fill_button(
                                    "oauth-login-btn",
                                    Some(YeziIcon::LogIn),
                                    if starting {
                                        t(locale, "oauth.starting")
                                    } else {
                                        t(locale, "oauth.login")
                                    },
                                    starting,
                                    theme,
                                    cx.listener(|this, _, _, cx| {
                                        this.start_login(cx);
                                    }),
                                ))
                            }),
                    ),
            )
            // Authorizing device flow instructions
            .when_some(
                match &self.flow {
                    DeviceFlowState::Authorizing {
                        user_code,
                        verification_uri,
                        ..
                    } => Some((user_code.clone(), verification_uri.clone())),
                    _ => None,
                },
                |this, (code, uri)| {
                    let code_copy = code.clone();
                    this.child(
                        v_flex()
                            .w_full()
                            .px(px(16.0))
                            .py(px(12.0))
                            .rounded(theme.radii.lg)
                            .bg(palette.bg_fill_control)
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "oauth.complete_in_browser").to_string()),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(theme.radii.sm)
                                            .bg(palette.bg_card)
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(theme.typography.xl)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .child(code.clone()),
                                    )
                                    .child(settings_fill_button(
                                        "oauth-copy-code",
                                        Some(if self.copied_code {
                                            YeziIcon::Check
                                        } else {
                                            YeziIcon::Copy
                                        }),
                                        if self.copied_code {
                                            t(locale, "oauth.copied")
                                        } else {
                                            t(locale, "oauth.copy_code")
                                        },
                                        false,
                                        theme,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                code_copy.clone(),
                                            ));
                                            this.copied_code = true;
                                            cx.notify();
                                            cx.spawn(async move |weak, cx| {
                                                cx.background_executor()
                                                    .timer(Duration::from_secs(2))
                                                    .await;
                                                let _ = weak.update(cx, |this, cx| {
                                                    this.copied_code = false;
                                                    cx.notify();
                                                });
                                            })
                                            .detach();
                                        }),
                                    ))
                                    .child(settings_fill_button_ext(
                                        "oauth-open-uri",
                                        None,
                                        t(locale, "oauth.open_auth_page"),
                                        Some(
                                            Icon::new(YeziIcon::ExternalLink)
                                                .size(px(13.0))
                                                .into_any_element(),
                                        ),
                                        false,
                                        theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.open_authorization(try_open_external_url, cx);
                                        }),
                                    ))
                                    .child(settings_fill_button(
                                        "oauth-cancel-poll-btn",
                                        None,
                                        t(locale, "common.cancel"),
                                        false,
                                        theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.cancel_polling();
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .when(self.open_failed, |el| {
                                el.child(InlineNotice::new(
                                    NoticeTone::Error,
                                    t_args(locale, "oauth.open_failed", &[("url", uri.as_str())]),
                                ))
                            })
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_tertiary)
                                    .child(t(locale, "oauth.enter_code_hint").to_string()),
                            ),
                    )
                },
            )
            .when_some(
                match &self.flow {
                    DeviceFlowState::Error { message } => Some(message.clone()),
                    _ => None,
                },
                |this, msg| this.child(InlineNotice::new(NoticeTone::Error, msg)),
            )
            // Expired / missing scope banners (hidden while authorizing)
            .when(!auth_active, |this| {
                this.when_some(oauth_user.as_ref().filter(|u| u.is_expired), |b, _| {
                    let msg = format!(
                        "{}: {}",
                        t(locale, "oauth.token_expired_title"),
                        t(locale, "oauth.token_expired_desc")
                    );
                    b.child(StatusBanner::new(NoticeTone::Warning, msg).action(
                        settings_fill_button(
                            "oauth-expired-reauth-btn",
                            None,
                            t(locale, "oauth.reauth_now"),
                            starting,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.start_login(cx);
                            }),
                        ),
                    ))
                })
                .when_some(
                    oauth_user
                        .as_ref()
                        .filter(|u| !u.is_expired)
                        .and_then(|u| select_scope_alert(u, locale)),
                    |b, desc| {
                        let msg = format!("{}: {}", t(locale, "oauth.scope_alert_title"), desc);
                        b.child(StatusBanner::new(NoticeTone::Warning, msg).action(
                            settings_fill_button(
                                "oauth-scope-reauth-btn",
                                None,
                                t(locale, "oauth.reauth"),
                                starting,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.start_login(cx);
                                }),
                            ),
                        ))
                    },
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};

    #[gpui::test]
    fn oauth_auto_open_and_manual_retry_share_the_device_session(cx: &mut TestAppContext) {
        let store = cx.new(|cx| AppStore::new(cx));
        let card = cx.new(|cx| OAuthAccountCard::new(store, cx));
        let uri = "https://github.com/login/device";
        let mut opened = Vec::new();
        card.update(cx, |card, cx| {
            card.begin_authorization(
                DeviceStartResult {
                    device_code: "fixture".into(),
                    user_code: "ABCD-1234".into(),
                    verification_uri: uri.into(),
                    expires_in: 900,
                    interval: 5,
                },
                |url, _| {
                    opened.push(url.to_owned());
                    Task::ready(false)
                },
                cx,
            );
        });
        cx.run_until_parked();
        card.update(cx, |card, cx| {
            assert!(card.open_failed);
            assert_eq!(opened, [uri]);
            let session = card.flow.clone();
            card.open_authorization(
                |url, _| {
                    opened.push(url.to_owned());
                    Task::ready(true)
                },
                cx,
            );
            assert_eq!(opened, [uri, uri]);
            assert!(!card.open_failed);
            assert_eq!(card.flow, session);
        });
        cx.run_until_parked();
        card.update(cx, |card, cx| {
            assert!(!card.open_failed);
            // 无运行时的测试窗口经公共入口返回失败，仍可继续使用原设备码。
            card.open_authorization(try_open_external_url, cx);
        });
        cx.run_until_parked();
        card.update(cx, |card, cx| {
            assert!(card.open_failed);
            assert!(matches!(card.flow, DeviceFlowState::Authorizing { .. }));
            card.open_authorization(try_open_external_url, cx);
            card.cancel_polling();
            card.open_authorization(|_, _| panic!("cancelled session opened"), cx);
        });
        cx.run_until_parked();
        assert!(!card.read_with(cx, |c, _| c.open_failed));
    }

    #[gpui::test]
    fn oauth_cancel_and_drop_advance_generation_and_prevent_poll_leaks(cx: &mut TestAppContext) {
        let store = cx.new(|cx| AppStore::new(cx));
        let card = cx.new(|cx| OAuthAccountCard::new(store.clone(), cx));

        let g0 = card.read_with(cx, |c, _| c.active_poll_gen());
        card.update(cx, |c, cx| {
            c.flow = DeviceFlowState::Authorizing {
                device_code: "dev_1".to_string(),
                user_code: "ABCD-1234".to_string(),
                verification_uri: "https://github.com/login/device".to_string(),
                interval_secs: 5,
                expires_at: None,
            };
            assert!(c.poll_active(g0, None, cx));
            if let DeviceFlowState::Authorizing { expires_at, .. } = &mut c.flow {
                *expires_at = Some(Instant::now());
            }
            assert!(!c.poll_active(g0, None, cx));
            assert!(matches!(c.flow, DeviceFlowState::Error { .. }));
            c.cancel_polling();
            assert!(!c.poll_active(g0, None, cx));
        });
        let g1 = card.read_with(cx, |c, _| c.active_poll_gen());
        assert_eq!(g1, g0 + 1);
        assert_eq!(
            card.read_with(cx, |c, _| c.flow_state().clone()),
            DeviceFlowState::Idle
        );
    }

    #[gpui::test]
    fn oauth_poll_receipt_preserves_committed_sign_in_only_for_current_generation(
        cx: &mut TestAppContext,
    ) {
        let store = cx.new(|cx| AppStore::new(cx));
        let card = cx.new(|cx| OAuthAccountCard::new(store, cx));
        card.update(cx, |card, cx| {
            let result = |status: &str| DevicePollResult {
                status: status.into(),
                message: None,
                retry_after_increment_secs: None,
            };
            let flow = |code: &str, expires_at| DeviceFlowState::Authorizing {
                device_code: code.into(),
                user_code: "ABCD-1234".into(),
                verification_uri: "https://example.invalid".into(),
                interval_secs: 5,
                expires_at: Some(expires_at),
            };
            let authorized = result("authorized");
            let generation = card.active_poll_gen();
            card.flow = flow("fixture", Instant::now() + Duration::from_secs(60));
            assert!(card.poll_active(generation, Some(&authorized), cx));
            card.flow = flow("fixture", Instant::now());
            assert!(card.poll_active(generation, Some(&authorized), cx));

            for receipt in [Some(result("pending")), Some(result("error")), None] {
                card.flow = flow("fixture", Instant::now());
                assert!(!card.poll_active(generation, receipt.as_ref(), cx));
                assert!(matches!(card.flow, DeviceFlowState::Error { .. }));
            }

            card.cancel_polling();
            assert!(!card.poll_active(generation, Some(&authorized), cx));
            let replacement = flow("replacement", Instant::now() + Duration::from_secs(60));
            card.flow = replacement.clone();
            assert!(!card.poll_active(generation, Some(&authorized), cx));
            assert_eq!(card.flow, replacement);
        });
    }

    #[test]
    fn slow_down_persists_interval_and_expiry_respects_deadline() {
        let mut interval = 5;
        for (increment, expected) in [(Some(5), 10), (None, 10), (Some(5), 15)] {
            interval = next_poll_interval(interval, increment);
            assert_eq!(interval, expected);
        }
        let now = Instant::now();
        assert!(!device_code_expired(None, now));
        assert!(!device_code_expired(
            Some(now + Duration::from_secs(60)),
            now
        ));
        assert!(device_code_expired(Some(now), now));
    }

    #[test]
    fn github_quota_updates_and_removals_are_per_resource() {
        use yezi_core::models::QuotaResource::*;
        let mut store = crate::stores::library_store::LibraryStore::new();
        for (resource, remaining) in [(Core, 42), (Search, 0), (Graphql, 31)] {
            store.upsert_host_quota(HostQuotaEvent {
                host: "github.com".into(),
                resource,
                rate_limit_remaining: Some(remaining),
                rate_limit_limit: Some(60),
                rate_limit_reset: None,
                revision: 0,
            });
        }
        let rows = format_all_quota_lines(&store.host_quotas, Locale::EnUs);
        assert_eq!(
            rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
            [
                "github.com · REST Core",
                "github.com · GraphQL",
                "github.com · REST Search"
            ]
        );
        store.upsert_host_quota(HostQuotaEvent {
            host: "github.com".into(),
            resource: Graphql,
            rate_limit_remaining: None,
            rate_limit_limit: None,
            rate_limit_reset: None,
            revision: 0,
        });
        assert_eq!(store.host_quotas.len(), 2);
        assert_eq!(
            store.host_quotas["github.com"].rate_limit_remaining,
            Some(42)
        );
        assert_eq!(
            store.host_quotas["github.com#search"].rate_limit_remaining,
            Some(0)
        );
    }

    #[test]
    fn quota_lines_cover_every_host_sorted() {
        let mut quotas = std::collections::HashMap::new();
        for host in ["gitlab.com", "github.com", "codeberg.org"] {
            quotas.insert(
                host.to_string(),
                HostQuotaEvent {
                    resource: Default::default(),
                    host: host.to_string(),
                    rate_limit_remaining: Some(10),
                    rate_limit_limit: Some(60),
                    revision: 0,
                    rate_limit_reset: None,
                },
            );
        }
        quotas.insert(
            "gitea.com".to_string(),
            HostQuotaEvent {
                resource: Default::default(),
                host: "gitea.com".to_string(),
                rate_limit_remaining: None,
                rate_limit_limit: None,
                revision: 0,
                rate_limit_reset: None,
            },
        );
        let hosts: Vec<String> = format_all_quota_lines(&quotas, Locale::EnUs)
            .into_iter()
            .map(|(h, _)| h)
            .collect();
        assert_eq!(
            hosts,
            vec!["codeberg.org", "github.com · REST Core", "gitlab.com"]
        );
    }

    #[test]
    fn scope_alert_reports_missing_user_and_org_scopes() {
        let missing_both = OAuthUser {
            login: "u".to_string(),
            avatar_url: String::new(),
            has_list_scope: false,
            has_org_scope: false,
            is_expired: false,
        };
        assert!(select_scope_alert(&missing_both, Locale::ZhCn).is_some());

        let ok = OAuthUser {
            login: "u".to_string(),
            avatar_url: String::new(),
            has_list_scope: true,
            has_org_scope: true,
            is_expired: false,
        };
        assert_eq!(select_scope_alert(&ok, Locale::ZhCn), None);
    }
}
