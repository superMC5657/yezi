//! 设置第 2 节：更新与规则（`UpdatesRulesSection`）：
//! 自动检查更新频率、内嵌 `ClientUpdateRow` 客户端更新、关注提醒频率、版本与隐藏规则弹窗入口。

use crate::assets::YeziIcon;
use crate::components::{
    CountBadge, InlineNotice, SegmentedControl, SegmentedOption, SegmentedVariant,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, OpenModal, UpdateFrequency, WatchNotifyFrequency};
use crate::theme::{NoticeTone, YeziTheme};
use crate::views::settings::client_update_row::ClientUpdateRow;
use crate::views::settings::{
    settings_fill_button_ext, settings_row, settings_row_label, settings_section,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, IntoElement,
    ParentElement as _, Render, Styled as _, Window,
};
use gpui_component::v_flex;

pub fn matches_updates_rules_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {} {}",
        t(locale, "settings.updates_rules"),
        t(locale, "settings.update_frequency"),
        t(locale, "client_update.title"),
        t(locale, "settings.watch_notify_frequency"),
        t(locale, "settings.rules_title"),
        t(locale, "settings.rules_btn"),
        "update frequency watch rules client",
        "更新 频率 关注 提醒 规则 客户端 检查",
    )
    .to_lowercase();
    hay.contains(&q)
}

/// 自动检查更新频率选项（顺序即渲染顺序）。
pub const UPDATE_FREQUENCY_OPTIONS: [(UpdateFrequency, &str); 2] = [
    (UpdateFrequency::Startup, "settings.freq_startup"),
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
        let (settings, rules_count) = {
            let s = self.app_store.read(cx);
            (s.library.settings.clone(), s.library.update_rules.len())
        };
        let store_rules = self.app_store.clone();
        let active_update_freq = match settings.update_frequency {
            UpdateFrequency::Manual => "manual",
            _ => "startup",
        };
        let active_watch_freq = match settings.watch_notify_frequency {
            WatchNotifyFrequency::Daily => "daily",
            WatchNotifyFrequency::Startup => "startup",
        };

        let card_body = v_flex()
            .w_full()
            .when_some(self.save_error.clone(), |this, err| {
                this.child(div().px(px(16.0)).pt(px(8.0)).child(InlineNotice::new(
                    NoticeTone::Error,
                    t_args(
                        locale,
                        "settings.persist_failed",
                        &[("error", err.as_str())],
                    ),
                )))
            })
            // Auto update check frequency
            .child(
                settings_row(false, theme)
                    .child(settings_row_label(
                        t(locale, "settings.update_frequency"),
                        theme,
                    ))
                    .child(
                        SegmentedControl::new(
                            "settings-update-freq-seg",
                            active_update_freq,
                            UPDATE_FREQUENCY_OPTIONS
                                .into_iter()
                                .map(|(freq, label_key)| {
                                    SegmentedOption::new(freq.as_str(), t(locale, label_key))
                                })
                                .collect(),
                            cx.listener(|this, v: &&str, _, cx| {
                                this.save("update_frequency", v, cx);
                            }),
                        )
                        .variant(SegmentedVariant::Inset),
                    ),
            )
            // Embedded client self-update row
            .child(self.client_update.clone())
            // Watch notify frequency
            .child(
                settings_row(false, theme)
                    .child(settings_row_label(
                        t(locale, "settings.watch_notify_frequency"),
                        theme,
                    ))
                    .child(
                        SegmentedControl::new(
                            "settings-watch-freq-seg",
                            active_watch_freq,
                            vec![
                                SegmentedOption::new(
                                    "startup",
                                    t(locale, "settings.watch_startup"),
                                ),
                                SegmentedOption::new("daily", t(locale, "settings.watch_daily")),
                            ],
                            cx.listener(|this, v: &&str, _, cx| {
                                this.save("watch_notify_frequency", v, cx);
                            }),
                        )
                        .variant(SegmentedVariant::Inset),
                    ),
            )
            // Version & hidden rules modal entry
            .child(
                settings_row(true, theme)
                    .child(settings_row_label(t(locale, "settings.rules_title"), theme))
                    .child(settings_fill_button_ext(
                        "settings-open-rules-modal",
                        Some(YeziIcon::Shield),
                        t(locale, "settings.rules_btn"),
                        (rules_count > 0).then(|| {
                            CountBadge::new(rules_count)
                                .hide_zero(true)
                                .into_any_element()
                        }),
                        false,
                        theme,
                        move |_, _, cx| {
                            store_rules.update(cx, |s, cx| {
                                s.open_modal(OpenModal::RulesManager, cx);
                            });
                        },
                    )),
            );

        settings_section(
            "settings-section-updates-rules",
            t(locale, "settings.updates_rules"),
            false,
            theme,
            card_body,
        )
    }
}
