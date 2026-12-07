//! 设置第 5 节：用户画像与隐私控制（`AffinityPrivacySection`，锚点 `#settings-affinity`）：
//! 本地信号源 / GitHub 信号源独立开关、画像统计摘要、增量同步及推荐反馈清空（二次确认）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{InlineConfirmState, InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::AppStore;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::sync::Arc;
use std::time::Duration;
use yezi_core::services::catalog_feed::AffinityProfileSummary;

pub fn matches_affinity_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {}",
        t(locale, "settings.affinity_profile"),
        t(locale, "affinity_privacy.title"),
        t(locale, "affinity_privacy.local_source"),
        t(locale, "affinity_privacy.github_source"),
        t(locale, "affinity_privacy.clear_feedback_btn"),
        "affinity privacy profile signal recommendation feedback",
    )
    .to_lowercase();
    hay.contains(&q)
}

pub struct AffinityPrivacySection {
    app_store: Entity<AppStore>,
    affinity_focus: FocusHandle,
    summary: Option<AffinityProfileSummary>,
    loaded: bool,
    syncing: bool,
    notice: Option<(NoticeTone, String)>,
    clear_confirm: Entity<InlineConfirmState>,
    highlighted: bool,
    _sub: Subscription,
}

impl Focusable for AffinityPrivacySection {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.affinity_focus.clone()
    }
}

impl AffinityPrivacySection {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let clear_confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(2400)));
        let sub = cx.observe(&clear_confirm, |_, _, cx| cx.notify());
        let mut sec = Self {
            app_store,
            affinity_focus: cx.focus_handle(),
            summary: None,
            loaded: false,
            syncing: false,
            notice: None,
            clear_confirm,
            highlighted: false,
            _sub: sub,
        };
        sec.reload_summary(cx);
        sec
    }

    pub fn set_highlighted(
        &mut self,
        highlighted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.highlighted = highlighted;
        if highlighted {
            window.focus(&self.affinity_focus, cx);
        }
        cx.notify();
    }

    pub fn reload_summary(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.loaded = true;
        if let Ok(sum) = global.core.social().get_affinity_profile_summary() {
            self.summary = Some(sum);
        }
    }

    fn toggle_setting(&mut self, key: &str, next_val: bool, cx: &mut Context<Self>) {
        self.notice = None;
        self.app_store.update(cx, |s, cx| {
            let _ = s.save_setting(key, if next_val { "true" } else { "false" }, None, cx);
        });
        self.reload_summary(cx);
        cx.notify();
    }

    fn handle_sync(&mut self, cx: &mut Context<Self>) {
        if self.syncing {
            return;
        }
        let settings = self.app_store.read(cx).library.settings.clone();
        let locale = Locale::current(cx);
        if !settings.enable_github_affinity {
            self.notice = Some((
                NoticeTone::Warning,
                t(locale, "affinity_privacy.sync_disabled_hint").to_string(),
            ));
            cx.notify();
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.syncing = true;
        self.notice = None;
        cx.notify();

        spawn_core(
            cx,
            async move { core.social().sync_affinity_signals().await },
            |this, res, cx| {
                this.syncing = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(_) => {
                        this.reload_summary(cx);
                        this.notice = Some((
                            NoticeTone::Success,
                            t(locale, "affinity_privacy.sync_ok").to_string(),
                        ));
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.notice = Some((
                            NoticeTone::Error,
                            t_args(
                                locale,
                                "affinity_privacy.action_failed",
                                &[("error", msg.as_str())],
                            ),
                        ));
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn handle_clear_feedback(&mut self, cx: &mut Context<Self>) {
        if !self.clear_confirm.read(cx).is_confirming() {
            self.clear_confirm.update(cx, |t, cx| t.begin(cx));
            return;
        }
        self.clear_confirm.update(cx, |t, cx| t.reset(cx));
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let locale = Locale::current(cx);
        match global.core.social().clear_feed_feedback() {
            Ok(count) => {
                let cnt = count.to_string();
                self.reload_summary(cx);
                self.notice = Some((
                    NoticeTone::Success,
                    t_args(
                        locale,
                        "affinity_privacy.clear_feedback_ok",
                        &[("count", cnt.as_str())],
                    ),
                ));
            }
            Err(err) => {
                let msg = err.to_string();
                self.notice = Some((
                    NoticeTone::Error,
                    t_args(
                        locale,
                        "affinity_privacy.action_failed",
                        &[("error", msg.as_str())],
                    ),
                ));
            }
        }
        cx.notify();
    }
}

impl Render for AffinityPrivacySection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.reload_summary(cx);
        }
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let settings = self.app_store.read(cx).library.settings.clone();
        let confirming_clear = self.clear_confirm.read(cx).is_confirming();

        let stats_chips: Vec<String> = if let Some(ref sum) = self.summary {
            vec![
                t_args(
                    locale,
                    "affinity_privacy.stat_favorites",
                    &[("count", &sum.favorites_count.to_string())],
                ),
                t_args(
                    locale,
                    "affinity_privacy.stat_watched",
                    &[("count", &sum.watched_count.to_string())],
                ),
                t_args(
                    locale,
                    "affinity_privacy.stat_installed",
                    &[("count", &sum.installed_count.to_string())],
                ),
                t_args(
                    locale,
                    "affinity_privacy.stat_starred",
                    &[("count", &sum.starred_repo_count.to_string())],
                ),
                t_args(
                    locale,
                    "affinity_privacy.stat_forked",
                    &[("count", &sum.forked_repo_count.to_string())],
                ),
                t_args(
                    locale,
                    "affinity_privacy.stat_owned",
                    &[("count", &sum.owned_repo_count.to_string())],
                ),
            ]
        } else {
            Vec::new()
        };

        v_flex()
            .id("settings-affinity")
            .track_focus(&self.affinity_focus)
            .w_full()
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(if self.highlighted {
                palette.border_nav_active
            } else {
                palette.border_subtle
            })
            .bg(palette.bg_card)
            .gap(px(10.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "settings.affinity_profile").to_string()),
                            )
                            .child(StatusTag::new(t(locale, "affinity_privacy.local_badge"))),
                    )
                    .child(
                        Button::new("affinity-sync-btn")
                            .secondary()
                            .xsmall()
                            .compact()
                            .disabled(self.syncing)
                            .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
                            .label(if self.syncing {
                                t(locale, "affinity_privacy.syncing")
                            } else {
                                t(locale, "affinity_privacy.sync_btn")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.handle_sync(cx);
                            })),
                    ),
            )
            .when_some(self.notice.clone(), |this, (tone, msg)| {
                this.child(InlineNotice::new(tone, msg))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .py(px(4.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .child(t(locale, "affinity_privacy.local_source").to_string()),
                    )
                    .child({
                        let enabled = settings.enable_local_affinity;
                        let btn = Button::new("affinity-toggle-local")
                            .xsmall()
                            .compact()
                            .label(if enabled {
                                t(locale, "affinity_privacy.source_on")
                            } else {
                                t(locale, "affinity_privacy.source_off")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_setting("enable_local_affinity", !enabled, cx);
                            }));
                        if enabled {
                            btn.primary()
                        } else {
                            btn.secondary()
                        }
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .py(px(4.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .child(t(locale, "affinity_privacy.github_source").to_string()),
                    )
                    .child({
                        let enabled = settings.enable_github_affinity;
                        let btn = Button::new("affinity-toggle-github")
                            .xsmall()
                            .compact()
                            .label(if enabled {
                                t(locale, "affinity_privacy.source_on")
                            } else {
                                t(locale, "affinity_privacy.source_off")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_setting("enable_github_affinity", !enabled, cx);
                            }));
                        if enabled {
                            btn.primary()
                        } else {
                            btn.secondary()
                        }
                    }),
            )
            .when(!stats_chips.is_empty(), |this| {
                this.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(stats_chips.into_iter().map(StatusTag::new)),
                )
            })
            .child(
                h_flex().w_full().justify_end().pt(px(4.0)).child(
                    Button::new("affinity-clear-feedback")
                        .danger()
                        .xsmall()
                        .compact()
                        .label(if confirming_clear {
                            t(locale, "affinity_privacy.clear_feedback_confirm")
                        } else {
                            t(locale, "affinity_privacy.clear_feedback_btn")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.handle_clear_feedback(cx);
                        })),
                ),
            )
    }
}
