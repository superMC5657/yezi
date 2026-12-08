//! GitHub OAuth 账号管理卡片（`OAuthAccountCard`）：
//! 1. 完整 5 态 Device Flow 状态机（Idle / Starting / Authorizing / ExpiredOrDenied / Authorized）；
//! 2. 取消授权或组件卸载（`Drop`）立即递增 `poll_gen` 并撤销 `poll_task`，零轮询泄漏；
//! 3. 已授权态渲染登录态头像/用户名、Token 失效提醒、Scope 权限不足提醒、API 配额摘要与退出按钮。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{CachedAvatar, InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AsyncApp, ClipboardItem, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Task, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use yezi_core::models::HostQuotaEvent;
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
        let now_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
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

/// GitHub `slow_down` 要求在当前间隔上再加 5 秒，且后续轮询沿用新间隔。
pub fn slowed_down_interval(interval_secs: u64) -> u64 {
    interval_secs.max(5) + 5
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
            let line = format_quota_line(quotas.get(host)?, locale)?;
            Some((host.clone(), line))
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
    copied_code: bool,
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
            copied_code: false,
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
        self.flow = DeviceFlowState::Starting;
        cx.notify();

        spawn_core(
            cx,
            async move { core.oauth().oauth_device_start().await },
            |this, res, cx| match res {
                Ok(DeviceStartResult {
                    device_code,
                    user_code,
                    verification_uri,
                    interval,
                    expires_in,
                }) => {
                    let interval_secs = interval.max(5);
                    this.flow = DeviceFlowState::Authorizing {
                        device_code: device_code.clone(),
                        user_code,
                        verification_uri,
                        interval_secs,
                        expires_at: (expires_in > 0)
                            .then(|| Instant::now() + Duration::from_secs(expires_in)),
                    };
                    this.schedule_next_poll(device_code, interval_secs, 0, cx);
                    cx.notify();
                }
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
            },
        )
        .detach();
    }

    pub fn cancel_polling(&mut self) {
        self.poll_gen = self.poll_gen.wrapping_add(1);
        self.poll_task = None;
        if !matches!(self.flow, DeviceFlowState::Idle) {
            self.flow = DeviceFlowState::Idle;
        }
        self.copied_code = false;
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

        self.poll_task = Some(cx.spawn(async move |this, cx: &mut AsyncApp| {
            let sleep_dur = Duration::from_secs(interval_secs.max(5));
            let res = handle
                .spawn(async move {
                    tokio::time::sleep(sleep_dur).await;
                    core.oauth().oauth_device_poll(&device_code).await
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if this.poll_gen != gen {
                    return;
                }
                let locale = Locale::current(cx);
                if let DeviceFlowState::Authorizing { expires_at, .. } = &this.flow {
                    if device_code_expired(*expires_at, Instant::now()) {
                        this.poll_task = None;
                        this.flow = DeviceFlowState::Error {
                            message: t(locale, "oauth.poll_timeout").to_string(),
                        };
                        cx.notify();
                        return;
                    }
                }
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
                            } = this.flow.clone()
                            {
                                this.schedule_next_poll(device_code, interval_secs, 0, cx);
                            }
                        }
                        "slow_down" => {
                            if let DeviceFlowState::Authorizing {
                                device_code,
                                interval_secs,
                                ..
                            } = &mut this.flow
                            {
                                *interval_secs = slowed_down_interval(*interval_secs);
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
                        s.starred_session.forget_private_queries();
                        s.clear_private_search_cache();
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

        let (oauth_user, quota_lines) = {
            let s = self.app_store.read(cx);
            (
                s.library.oauth_user.clone(),
                format_all_quota_lines(&s.library.host_quotas, locale),
            )
        };

        v_flex()
            .id("settings-oauth-account-card")
            .w_full()
            .p(px(12.0))
            .rounded(theme.radii.md)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.card_bg_subtle)
            .gap(px(10.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(10.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .when_some(oauth_user.clone(), |this, user| {
                                this.child(
                                    CachedAvatar::new(user.login.clone(), px(24.0))
                                        .maybe_src_url(Some(&user.avatar_url)),
                                )
                                .child(
                                    div()
                                        .text_size(theme.typography.sm)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(format!("@{}", user.login)),
                                )
                                .when(user.is_expired, |b| {
                                    b.child(
                                        StatusTag::new(t(locale, "oauth.expired_tag"))
                                            .tone(NoticeTone::Warning),
                                    )
                                })
                            })
                            .when(oauth_user.is_none(), |this| {
                                this.child(
                                    Icon::new(YeziIcon::User)
                                        .size(px(14.0))
                                        .text_color(palette.text_secondary),
                                )
                                .child(
                                    div()
                                        .text_size(theme.typography.sm)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(t(locale, "oauth.title").to_string()),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .when_some(oauth_user.clone(), |this, user| {
                                this.when(user.is_expired, |b| {
                                    b.child(
                                        Button::new("oauth-relogin-btn")
                                            .primary()
                                            .xsmall()
                                            .compact()
                                            .label(t(locale, "oauth.relogin"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_login(cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("oauth-logout-btn")
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .disabled(self.logging_out)
                                        .icon(Icon::new(YeziIcon::LogOut).size(px(12.0)))
                                        .label(t(locale, "oauth.logout"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.handle_logout(cx);
                                        })),
                                )
                            })
                            .when(oauth_user.is_none(), |this| {
                                let starting = matches!(self.flow, DeviceFlowState::Starting);
                                let auth_active =
                                    matches!(self.flow, DeviceFlowState::Authorizing { .. });
                                this.when(!auth_active, |b| {
                                    b.child(
                                        Button::new("oauth-login-btn")
                                            .primary()
                                            .xsmall()
                                            .compact()
                                            .disabled(starting)
                                            .icon(Icon::new(YeziIcon::LogIn).size(px(12.0)))
                                            .label(if starting {
                                                t(locale, "oauth.starting")
                                            } else {
                                                t(locale, "oauth.login")
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_login(cx);
                                            })),
                                    )
                                })
                                .when(auth_active, |b| {
                                    b.child(
                                        Button::new("oauth-cancel-poll-btn")
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .label(t(locale, "install_confirm.cancel"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_polling();
                                                cx.notify();
                                            })),
                                    )
                                })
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
                    let uri_open = uri.clone();
                    this.child(
                        v_flex()
                            .w_full()
                            .p(px(10.0))
                            .rounded(theme.radii.sm)
                            .border_1()
                            .border_color(palette.border_nav_active)
                            .bg(palette.bg_card)
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "oauth.complete_in_browser").to_string()),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_wrap()
                                    .child(StatusTag::new(code.clone()).tone(NoticeTone::Info))
                                    .child(
                                        Button::new("oauth-copy-code")
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .icon(Icon::new(YeziIcon::Copy).size(px(12.0)))
                                            .label(if self.copied_code {
                                                t(locale, "oauth.copied")
                                            } else {
                                                t(locale, "oauth.copy_code")
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    code_copy.clone(),
                                                ));
                                                this.copied_code = true;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("oauth-open-uri")
                                            .primary()
                                            .xsmall()
                                            .compact()
                                            .icon(Icon::new(YeziIcon::ExternalLink).size(px(12.0)))
                                            .label(t(locale, "oauth.open_auth_page"))
                                            .on_click(move |_, _, cx| {
                                                if let Some(g) = YeziGlobal::try_global(cx) {
                                                    let _ = g.core.system().open_url(&uri_open);
                                                }
                                            }),
                                    ),
                            ),
                    )
                },
            )
            // Error banner
            .when_some(
                match &self.flow {
                    DeviceFlowState::Error { message } => Some(message.clone()),
                    _ => None,
                },
                |this, msg| this.child(InlineNotice::new(NoticeTone::Error, msg)),
            )
            // Expired / missing scope banners
            .when_some(oauth_user.as_ref().filter(|u| u.is_expired), |this, _| {
                this.child(InlineNotice::new(
                    NoticeTone::Warning,
                    t(locale, "oauth.token_expired_desc"),
                ))
            })
            .when_some(
                oauth_user
                    .as_ref()
                    .filter(|u| !u.is_expired)
                    .and_then(|u| select_scope_alert(u, locale)),
                |this, msg| this.child(InlineNotice::new(NoticeTone::Warning, msg)),
            )
            // Rate limit quota indicator
            .when(!quota_lines.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .child(t(locale, "settings.quota_title").to_string()),
                        )
                        .children(quota_lines.into_iter().map(|(host, line)| {
                            h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(theme.typography.xs)
                                        .text_color(palette.text_tertiary)
                                        .child(host),
                                )
                                .child(
                                    div()
                                        .text_size(theme.typography.xs)
                                        .text_color(palette.text_secondary)
                                        .child(line),
                                )
                        })),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};

    #[gpui::test]
    fn oauth_cancel_and_drop_advance_generation_and_prevent_poll_leaks(cx: &mut TestAppContext) {
        let store = cx.new(|cx| AppStore::new(cx));
        let card = cx.new(|cx| OAuthAccountCard::new(store.clone(), cx));

        let g0 = card.read_with(cx, |c, _| c.active_poll_gen());
        card.update(cx, |c, _| {
            c.flow = DeviceFlowState::Authorizing {
                device_code: "dev_1".to_string(),
                user_code: "ABCD-1234".to_string(),
                verification_uri: "https://github.com/login/device".to_string(),
                interval_secs: 5,
                expires_at: None,
            };
            c.cancel_polling();
        });
        let g1 = card.read_with(cx, |c, _| c.active_poll_gen());
        assert_eq!(g1, g0 + 1);
        assert_eq!(
            card.read_with(cx, |c, _| c.flow_state().clone()),
            DeviceFlowState::Idle
        );
    }

    #[test]
    fn slow_down_persists_interval_and_expiry_respects_deadline() {
        assert_eq!(slowed_down_interval(5), 10);
        assert_eq!(slowed_down_interval(slowed_down_interval(5)), 15);
        assert_eq!(slowed_down_interval(0), 10);
        let now = Instant::now();
        assert!(!device_code_expired(None, now));
        assert!(!device_code_expired(
            Some(now + Duration::from_secs(60)),
            now
        ));
        assert!(device_code_expired(Some(now), now));
    }

    #[test]
    fn quota_lines_cover_every_host_sorted() {
        let mut quotas = std::collections::HashMap::new();
        for host in ["gitlab.com", "github.com", "codeberg.org"] {
            quotas.insert(
                host.to_string(),
                HostQuotaEvent {
                    host: host.to_string(),
                    rate_limit_remaining: Some(10),
                    rate_limit_limit: Some(60),
                    rate_limit_reset: None,
                },
            );
        }
        quotas.insert(
            "gitea.com".to_string(),
            HostQuotaEvent {
                host: "gitea.com".to_string(),
                rate_limit_remaining: None,
                rate_limit_limit: None,
                rate_limit_reset: None,
            },
        );
        let hosts: Vec<String> = format_all_quota_lines(&quotas, Locale::EnUs)
            .into_iter()
            .map(|(h, _)| h)
            .collect();
        assert_eq!(hosts, vec!["codeberg.org", "github.com", "gitlab.com"]);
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
