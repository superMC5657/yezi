//! 设置第 2 节：更新与规则（`UpdatesRulesSection`）：
//! 启动时检查更新开关、内嵌 `ClientUpdateRow` 客户端更新、关注提醒频率、版本与隐藏规则弹窗入口。

use crate::assets::YeziIcon;
use crate::components::settings_row::{
    settings_notice, settings_section, settings_switch, SettingsRow, SettingsSelect,
};
use crate::components::ActionButton;
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, OpenModal, UpdateFrequency, WatchNotifyFrequency};
use crate::theme::{NoticeTone, YeziTheme};
use crate::views::settings::client_update_row::ClientUpdateRow;
use gpui::{
    prelude::FluentBuilder as _, AppContext as _, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Window,
};
use gpui_component::v_flex;

pub fn matches_updates_rules_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {}",
        t(locale, "settings.updates_rules"),
        t(locale, "settings.update_frequency"),
        t(locale, "client_update.title"),
        t(locale, "settings.watch_notify_frequency"),
        t(locale, "settings.rules_title"),
        "update frequency watch rules client",
        "更新 频率 关注 提醒 规则 客户端 检查",
    )
    .to_lowercase();
    hay.contains(&q)
}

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
        let checks_on_startup = settings.update_frequency != UpdateFrequency::Manual;
        let active_update_freq = if checks_on_startup {
            "startup"
        } else {
            "manual"
        };
        let active_watch_freq = match settings.watch_notify_frequency {
            WatchNotifyFrequency::Daily => "daily",
            WatchNotifyFrequency::Startup => "startup",
        };

        let update_label = t(locale, "settings.update_frequency");
        let watch_label = t(locale, "settings.watch_notify_frequency");
        let rules_label = t(locale, "settings.rules_title");

        let card_body = v_flex()
            .debug_selector(|| format!("settings-update-frequency-{active_update_freq}"))
            .w_full()
            .child(
                SettingsRow::new(update_label)
                    .first()
                    .control(settings_switch(
                        "settings-update-on-startup",
                        update_label,
                        checks_on_startup,
                        false,
                        theme,
                        cx.listener(|this, on: &bool, _, cx| {
                            let value = if *on { "startup" } else { "manual" };
                            this.save("update_frequency", value, cx);
                        }),
                    )),
            )
            .child(self.client_update.clone())
            .child(SettingsRow::new(watch_label).control(SettingsSelect::new(
                "settings-watch-frequency-select",
                watch_label,
                active_watch_freq,
                vec![
                    ("startup", t(locale, "settings.watch_startup").into(), None),
                    ("daily", t(locale, "settings.watch_daily").into(), None),
                ],
                cx.listener(|this, v: &&str, _, cx| {
                    this.save("watch_notify_frequency", v, cx);
                }),
            )))
            .child(
                SettingsRow::new(rules_label)
                    .count(rules_count)
                    .icon_button(
                        ActionButton::icon_only(
                            "settings-open-rules-modal",
                            YeziIcon::ChevronRight,
                            rules_label,
                        )
                        .on_click(move |_, _, cx| {
                            store_rules.update(cx, |s, cx| {
                                s.open_modal(OpenModal::RulesManager, cx);
                            });
                        }),
                    ),
            )
            .when_some(self.save_error.clone(), |this, err| {
                this.child(settings_notice(
                    NoticeTone::Error,
                    t_args(
                        locale,
                        "settings.persist_failed",
                        &[("error", err.as_str())],
                    ),
                ))
            });

        settings_section(
            "settings-section-updates-rules",
            t(locale, "settings.updates_rules"),
            false,
            theme,
            card_body,
        )
    }
}
