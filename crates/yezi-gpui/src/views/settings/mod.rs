//! 设置视图（`SettingsView`）：
//! 按规范顺序聚合 6 大分组（外观 / 更新与规则 / 存储与安装 / 网络与账号 / 用户画像 / 数据与备份），
//! 支持页内实时关键词筛选，以及 `ViewFocus::SettingsAccount` (`#settings-account`) /
//! `ViewFocus::SettingsAffinity` (`#settings-affinity`) 跨页深链锚点滚动定位与高亮。

pub mod affinity_privacy;
pub mod appearance;
pub mod client_update_row;
pub mod data_backup;
pub mod network_account;
pub mod oauth_account_card;
pub mod storage;
pub mod updates_rules;

use crate::assets::YeziIcon;
use crate::components::EmptyState;
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, ViewFocus, ViewType};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use affinity_privacy::{matches_affinity_search, AffinityPrivacySection};
use appearance::{matches_appearance_search, AppearanceSection};
use data_backup::{matches_data_backup_search, DataBackupSection};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Sizable as _};
use network_account::{matches_network_search, NetworkAccountSection};
use storage::{matches_storage_search, StorageSection};
use updates_rules::{matches_updates_rules_search, UpdatesRulesSection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsAnchor {
    Account,
    Affinity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleSettingsSections {
    pub appearance: bool,
    pub updates_rules: bool,
    pub storage: bool,
    pub network: bool,
    pub affinity: bool,
    pub data_backup: bool,
}

impl VisibleSettingsSections {
    pub fn any(&self) -> bool {
        self.appearance
            || self.updates_rules
            || self.storage
            || self.network
            || self.affinity
            || self.data_backup
    }
}

pub fn filter_settings_sections(query: &str, locale: Locale) -> VisibleSettingsSections {
    VisibleSettingsSections {
        appearance: matches_appearance_search(query, locale),
        updates_rules: matches_updates_rules_search(query, locale),
        storage: matches_storage_search(query, locale),
        network: matches_network_search(query, locale),
        affinity: matches_affinity_search(query, locale),
        data_backup: matches_data_backup_search(query, locale),
    }
}

pub struct SettingsView {
    app_store: Entity<AppStore>,
    search_input: Entity<InputState>,
    search_query: String,
    active_anchor: Option<SettingsAnchor>,

    appearance: Entity<AppearanceSection>,
    updates_rules: Entity<UpdatesRulesSection>,
    storage: Entity<StorageSection>,
    network: Entity<NetworkAccountSection>,
    affinity: Entity<AffinityPrivacySection>,
    data_backup: Entity<DataBackupSection>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::current(cx);
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "settings.search_placeholder"))
        });

        let appearance = cx.new(|cx| AppearanceSection::new(app_store.clone(), cx));
        let updates_rules = cx.new(|cx| UpdatesRulesSection::new(app_store.clone(), cx));
        let storage = cx.new(|cx| StorageSection::new(app_store.clone(), cx));
        let network = cx.new(|cx| NetworkAccountSection::new(app_store.clone(), window, cx));
        let affinity = cx.new(|cx| AffinityPrivacySection::new(app_store.clone(), cx));
        let data_backup = cx.new(|cx| DataBackupSection::new(app_store.clone(), cx));

        let sub_input = cx.subscribe(&search_input, |this, state, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let next = state.read(cx).value().to_string();
                if this.search_query != next {
                    this.search_query = next;
                    cx.notify();
                }
            }
        });
        let sub_store = cx.observe(&app_store, |_, _, cx| cx.notify());

        let subs = vec![
            sub_input,
            sub_store,
            cx.observe(&appearance, |_, _, cx| cx.notify()),
            cx.observe(&updates_rules, |_, _, cx| cx.notify()),
            cx.observe(&storage, |_, _, cx| cx.notify()),
            cx.observe(&network, |_, _, cx| cx.notify()),
            cx.observe(&affinity, |_, _, cx| cx.notify()),
            cx.observe(&data_backup, |_, _, cx| cx.notify()),
        ];

        Self {
            app_store,
            search_input,
            search_query: String::new(),
            active_anchor: None,
            appearance,
            updates_rules,
            storage,
            network,
            affinity,
            data_backup,
            _subscriptions: subs,
        }
    }

    pub fn active_anchor(&self) -> Option<SettingsAnchor> {
        self.active_anchor
    }

    fn consume_navigation_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.app_store.read(cx).navigation.current_view != ViewType::Settings {
            return;
        }
        let focus = self
            .app_store
            .update(cx, |s, _| s.navigation.consume_view_focus());
        match focus {
            Some(ViewFocus::SettingsAccount) => {
                self.app_store.update(cx, |s, cx| {
                    s.save_scroll_offset(ViewType::Settings, 480.0);
                    cx.notify();
                });
                self.active_anchor = Some(SettingsAnchor::Account);
                self.network
                    .update(cx, |n, cx| n.set_account_highlighted(true, window, cx));
                self.affinity
                    .update(cx, |a, cx| a.set_highlighted(false, window, cx));
            }
            Some(ViewFocus::SettingsAffinity) => {
                self.app_store.update(cx, |s, cx| {
                    s.save_scroll_offset(ViewType::Settings, 820.0);
                    cx.notify();
                });
                self.active_anchor = Some(SettingsAnchor::Affinity);
                self.affinity
                    .update(cx, |a, cx| a.set_highlighted(true, window, cx));
                self.network
                    .update(cx, |n, cx| n.set_account_highlighted(false, window, cx));
            }
            _ => {}
        }
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_query.clear();
        self.search_input.update(cx, |i, cx| {
            i.set_value(String::new(), window, cx);
        });
        cx.notify();
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.consume_navigation_focus(window, cx);
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let visible = filter_settings_sections(&self.search_query, locale);

        let mut sections: Vec<AnyElement> = Vec::new();
        if visible.appearance {
            sections.push(self.appearance.clone().into_any_element());
        }
        if visible.updates_rules {
            sections.push(self.updates_rules.clone().into_any_element());
        }
        if visible.storage {
            sections.push(self.storage.clone().into_any_element());
        }
        if visible.network {
            sections.push(self.network.clone().into_any_element());
        }
        if visible.affinity {
            sections.push(self.affinity.clone().into_any_element());
        }
        if visible.data_backup {
            sections.push(self.data_backup.clone().into_any_element());
        }

        v_flex()
            .id("settings-view")
            .w_full()
            .max_w(px(860.0))
            .mx_auto()
            .px(px(24.0))
            .py(px(20.0))
            .gap(px(16.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(12.0))
                    .pb(px(8.0))
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .child(
                        div()
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(t(locale, "nav.items.settings").to_string()),
                    )
                    .child(
                        div()
                            .w(px(240.0))
                            .child(Input::new(&self.search_input).small().cleanable(true)),
                    ),
            )
            .when(visible.any(), |this| this.children(sections))
            .when(!visible.any(), |this| {
                this.child(
                    EmptyState::new()
                        .icon(YeziIcon::Search)
                        .title(t(locale, "settings.search_no_results"))
                        .action(
                            Button::new("settings-clear-search")
                                .secondary()
                                .small()
                                .label(t(locale, "settings.search_clear"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_search(window, cx);
                                })),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use gpui::{size, TestAppContext, VisualTestContext};
    use gpui_component::Root;

    #[gpui::test]
    fn settings_view_consumes_anchor_focus_and_highlights_target(cx: &mut TestAppContext) {
        let (store, view, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.navigate_with_focus(ViewType::Settings, Some(ViewFocus::SettingsAccount), cx);
            });
            let mut slot = None;
            let st = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let v = cx.new(|cx| SettingsView::new(st, window, cx));
                    slot = Some(v.clone());
                    cx.new(|cx| Root::new(v, window, cx))
                })
                .unwrap();
            (store, slot.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1000.0), px(800.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        cx.read(|cx| {
            assert_eq!(view.read(cx).active_anchor(), Some(SettingsAnchor::Account));
            assert_eq!(store.read(cx).navigation.view_focus, None);
        });

        let all_match = filter_settings_sections("", Locale::ZhCn);
        assert!(all_match.any());
        let oauth_only = filter_settings_sections("oauth", Locale::EnUs);
        assert!(oauth_only.network);
        assert!(!oauth_only.appearance);
    }
}
