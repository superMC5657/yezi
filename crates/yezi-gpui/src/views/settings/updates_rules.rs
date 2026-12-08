//! 设置第 2 节：更新与规则（`UpdatesRulesSection`）：
//! 开机自启（`launch_on_startup`）、自动检查更新频率、内嵌 `ClientUpdateRow` 客户端更新、
//! 关注提醒频率、版本与隐藏规则弹窗入口。

use crate::assets::YeziIcon;
use crate::components::{CountBadge, InlineNotice};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, OpenModal, UpdateFrequency, WatchNotifyFrequency};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::settings::client_update_row::ClientUpdateRow;
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};

pub fn matches_updates_rules_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {} {}",
        t(locale, "settings.updates_rules"),
        t(locale, "settings.launch_on_startup"),
        t(locale, "settings.update_frequency"),
        t(locale, "client_update.title"),
        t(locale, "settings.watch_notify_frequency"),
        t(locale, "settings.rules_title"),
        t(locale, "settings.rules_btn"),
        "autostart update frequency watch rules client",
    )
    .to_lowercase();
    hay.contains(&q)
}

/// 自动检查更新频率选项（顺序即渲染顺序）。
pub const UPDATE_FREQUENCY_OPTIONS: [(UpdateFrequency, &str); 3] = [
    (UpdateFrequency::Startup, "settings.freq_startup"),
    (UpdateFrequency::Daily, "settings.freq_daily"),
    (UpdateFrequency::Manual, "settings.freq_manual"),
];

pub struct UpdatesRulesSection {
    app_store: Entity<AppStore>,
    client_update: Entity<ClientUpdateRow>,
    save_error: Option<String>,
}

impl UpdatesRulesSection {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let client_update = cx.new(|cx| ClientUpdateRow::new(app_store.clone(), cx));
        Self {
            app_store,
            client_update,
            save_error: None,
        }
    }

    pub fn client_update(&self) -> &Entity<ClientUpdateRow> {
        &self.client_update
    }

    fn save(&mut self, key: &str, value: &str, cx: &mut Context<Self>) {
        self.save_error = self
            .app_store
            .update(cx, |s, cx| s.save_setting(key, value, None, cx))
            .err();
        cx.notify();
    }
}

impl Render for UpdatesRulesSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (settings, rules_count) = {
            let s = self.app_store.read(cx);
            (s.library.settings.clone(), s.library.update_rules.len())
        };
        let store_rules = self.app_store.clone();

        v_flex()
            .id("settings-section-updates-rules")
            .w_full()
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .gap(px(6.0))
            .child(
                div()
                    .pb(px(6.0))
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .text_color(palette.text_primary)
                    .child(t(locale, "settings.updates_rules").to_string()),
            )
            .when_some(self.save_error.clone(), |this, err| {
                this.child(InlineNotice::new(
                    NoticeTone::Error,
                    t_args(
                        locale,
                        "settings.persist_failed",
                        &[("error", err.as_str())],
                    ),
                ))
            })
            // Launch on startup
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .py(px(6.0))
                    .child(
                        v_flex()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "settings.launch_on_startup").to_string()),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .child(
                                        t(locale, "settings.launch_on_startup_desc").to_string(),
                                    ),
                            ),
                    )
                    .child({
                        let enabled = settings.launch_on_startup;
                        let btn = Button::new("settings-launch-on-startup")
                            .xsmall()
                            .compact()
                            .label(if enabled {
                                t(locale, "affinity_privacy.source_on")
                            } else {
                                t(locale, "affinity_privacy.source_off")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.save(
                                    "launch_on_startup",
                                    if enabled { "false" } else { "true" },
                                    cx,
                                );
                            }));
                        if enabled {
                            btn.primary()
                        } else {
                            btn.secondary()
                        }
                    }),
            )
            // Auto update check frequency
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .py(px(6.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .child(t(locale, "settings.update_frequency").to_string()),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .children(UPDATE_FREQUENCY_OPTIONS.into_iter().map(
                                |(freq, label_key)| {
                                    let raw = freq.as_str();
                                    let active = settings.update_frequency == freq;
                                    let btn =
                                        Button::new(SharedString::from(format!("upd-freq-{raw}")))
                                            .xsmall()
                                            .compact()
                                            .label(t(locale, label_key))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.save("update_frequency", raw, cx);
                                            }));
                                    if active {
                                        btn.primary()
                                    } else {
                                        btn.secondary()
                                    }
                                },
                            )),
                    ),
            )
            // Embedded client self-update row
            .child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .child(self.client_update.clone()),
            )
            // Watch notify frequency
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .py(px(6.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .child(t(locale, "settings.watch_notify_frequency").to_string()),
                    )
                    .child(
                        h_flex().gap(px(6.0)).children(
                            [
                                (
                                    WatchNotifyFrequency::Startup,
                                    "settings.watch_startup",
                                    "startup",
                                ),
                                (WatchNotifyFrequency::Daily, "settings.watch_daily", "daily"),
                            ]
                            .into_iter()
                            .map(|(freq, label_key, raw)| {
                                let active = settings.watch_notify_frequency == freq;
                                let btn =
                                    Button::new(SharedString::from(format!("watch-freq-{raw}")))
                                        .xsmall()
                                        .compact()
                                        .label(t(locale, label_key))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.save("watch_notify_frequency", raw, cx);
                                        }));
                                if active {
                                    btn.primary()
                                } else {
                                    btn.secondary()
                                }
                            }),
                        ),
                    ),
            )
            // Version & hidden rules modal entry
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .py(px(6.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .child(t(locale, "settings.rules_title").to_string()),
                    )
                    .child(
                        Button::new("settings-open-rules-modal")
                            .secondary()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::Shield).size(px(12.0)))
                            .label(t(locale, "settings.rules_btn"))
                            .child(CountBadge::new(rules_count).hide_zero(true))
                            .on_click(move |_, _, cx| {
                                store_rules.update(cx, |s, cx| {
                                    s.open_modal(OpenModal::RulesManager, cx);
                                });
                            }),
                    ),
            )
    }
}
