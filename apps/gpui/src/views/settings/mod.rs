//! 设置视图（`SettingsView`）：
//! 按规范顺序聚合 6 大分组（外观 / 更新与规则 / 存储与安装 / 网络与账号 / 用户画像 / 数据与备份），
//! 支持页内实时关键词筛选，以及 `ViewFocus::SettingsAccount` (`#settings-account`) /
//! `ViewFocus::SettingsAffinity` (`#settings-affinity`) 跨页深链锚点滚动定位与高亮：
//! 在 store 观察回调中消费焦点（不在 `render` 内改写状态）、清空页内搜索保证目标可见，
//! 再经 `ViewShell::scroll_to_anchor_after_render` 以目标元素 prepaint 坐标精准滚动。

mod affinity_interests_row;
pub mod affinity_privacy;
pub mod appearance;
pub mod client_update_row;
pub mod data_backup;
pub mod network_account;
pub mod oauth_account_card;
pub mod storage;
pub mod updates_rules;

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::settings_row::field_surface;
use crate::components::{bare_input, layout, PageHeader};
use crate::i18n::{t, t_static, Locale};
use crate::stores::{AppStore, ViewFocus, ViewType};
use crate::theme::YeziTheme;
use crate::views::ViewShell;
use affinity_privacy::{matches_affinity_search, AffinityPrivacySection};
use appearance::{matches_appearance_search, AppearanceSection};
use data_backup::{matches_data_backup_search, DataBackupSection};
use gpui::Focusable as _;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{v_flex, Icon};
use network_account::{matches_network_search, NetworkAccountSection};
use std::cell::Cell;
use std::rc::Rc;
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

/// 将深链焦点映射为设置页锚点。
pub fn anchor_for_focus(focus: Option<ViewFocus>) -> Option<SettingsAnchor> {
    match focus {
        Some(ViewFocus::SettingsAccount) => Some(SettingsAnchor::Account),
        Some(ViewFocus::SettingsAffinity) => Some(SettingsAnchor::Affinity),
        _ => None,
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
    /// `#settings-affinity` 区块最近一次 prepaint 的窗口坐标顶部。
    affinity_anchor_top: Rc<Cell<Option<Pixels>>>,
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
        let storage = cx.new(|cx| StorageSection::new(app_store.clone(), window, cx));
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
        let sub_store = cx.observe_in(&app_store, window, |this, store, window, cx| {
            // No stored render projection: on re-entry the sections read the current store.
            if store.read(cx).current_view() == ViewType::Settings {
                this.consume_navigation_focus(window, cx);
                cx.notify();
            }
        });

        let mut view = Self {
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
            affinity_anchor_top: Rc::new(Cell::new(None)),
            _subscriptions: vec![sub_input, sub_store],
        };
        view.consume_navigation_focus(window, cx);
        view
    }

    pub fn active_anchor(&self) -> Option<SettingsAnchor> {
        self.active_anchor
    }

    fn consume_navigation_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending = {
            let nav = &self.app_store.read(cx).navigation;
            nav.current_view == ViewType::Settings && anchor_for_focus(nav.view_focus).is_some()
        };
        if !pending {
            return;
        }
        let focus = self
            .app_store
            .update(cx, |s, _| s.navigation.consume_view_focus());
        let Some(anchor) = anchor_for_focus(focus) else {
            return;
        };
        // 目标区块可能被页内搜索筛掉，先清空搜索保证其渲染。
        if !self.search_query.is_empty() {
            self.clear_search(window, cx);
        }
        self.active_anchor = Some(anchor);
        let account = anchor == SettingsAnchor::Account;
        self.network
            .update(cx, |n, cx| n.set_account_highlighted(account, window, cx));
        self.affinity
            .update(cx, |a, cx| a.set_highlighted(!account, window, cx));
        self.request_anchor_scroll(anchor, cx);
    }

    /// 委托 `ViewShell` 在下一帧内容 prepaint 后按锚点元素的真实坐标滚动。
    fn request_anchor_scroll(&self, anchor: SettingsAnchor, cx: &mut Context<Self>) {
        let cell = match anchor {
            SettingsAnchor::Account => self.network.read(cx).account_anchor_top(),
            SettingsAnchor::Affinity => Rc::clone(&self.affinity_anchor_top),
        };
        // 丢弃上一帧坐标，等待本次渲染重新测量（目标未就绪时 ViewShell 自动重试）。
        cell.set(None);
        // 首次打开设置时，路由正在 ViewShell 的 render 内构造本视图。
        let store = self.app_store.clone();
        cx.defer(move |cx| {
            if store.read(cx).current_view() == ViewType::Settings {
                if let Some(shell) = ViewShell::try_global(cx) {
                    shell.update(cx, |shell, cx| {
                        shell.scroll_to_anchor_after_render(move |_, _| cell.get(), cx);
                    });
                }
            }
        });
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
        crate::frame_trace::count("render.settings");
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
            let anchor = Rc::clone(&self.affinity_anchor_top);
            sections.push(
                div()
                    .w_full()
                    .on_children_prepainted(move |bounds, _, _| {
                        anchor.set(bounds.first().map(|b| b.origin.y));
                    })
                    .child(self.affinity.clone())
                    .into_any_element(),
            );
        }
        if visible.data_backup {
            sections.push(self.data_backup.clone().into_any_element());
        }

        let search_focused = self
            .search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let search_box = field_surface(search_focused, theme)
            .debug_selector(|| "settings-search-box".into())
            .w(px(200.0))
            .h(theme.space(28.0))
            .px(px(8.0))
            .gap(px(6.0))
            .items_center()
            .child(
                Icon::new(YeziIcon::Search)
                    .size(px(12.0))
                    .text_color(if search_focused {
                        palette.text_primary
                    } else {
                        palette.text_tertiary
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(bare_input(&self.search_input, theme)),
            )
            .when(!self.search_query.is_empty(), |this| {
                this.child(
                    div()
                        .id("settings-search-clear")
                        .debug_selector(|| "settings-search-clear".into())
                        .card_focus(palette.focus_ring, t(locale, "settings.search_clear"))
                        .p(px(2.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme.radii.xs)
                        .text_color(palette.text_tertiary)
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_search(window, cx);
                            window.focus(&this.search_input.read(cx).focus_handle(cx), cx);
                        }))
                        .child(Icon::new(YeziIcon::X).size(px(12.0))),
                )
            });

        v_flex()
            .id("settings-view")
            .w_full()
            // 标题与控件分列两端，过宽时视线难以对上同一行
            .max_w(theme.space(layout().settings_max_width))
            .mx_auto()
            .child(PageHeader::new(t_static(locale, "nav.items.settings")).actions(search_box))
            .when(visible.any(), |this| {
                this.child(v_flex().w_full().gap(px(20.0)).children(sections))
            })
            .when(!visible.any(), |this| {
                this.child(
                    div()
                        .w_full()
                        .py(px(40.0))
                        .text_center()
                        .text_size(theme.typography.base)
                        .text_color(palette.text_tertiary)
                        .child(t_static(locale, "settings.search_no_results")),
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

    #[test]
    fn history_title_in_recovery_guidance_finds_storage() {
        for (locale, title) in [
            (Locale::ZhCn, "记录与备份"),
            (Locale::EnUs, "  History and backups  "),
        ] {
            assert!(filter_settings_sections(title, locale).storage, "{title}");
        }
    }

    #[gpui::test]
    fn round_two_settings_clear_search_returns_focus_to_the_query(cx: &mut TestAppContext) {
        use crate::components::app_card::press_card_key;
        let (view, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);

                let view = cx.new(|cx| SettingsView::new(store, window, cx));

                (view.clone(), Root::new(view, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(600.), px(720.)));
        vcx.update(|window, cx| {
            let input = view.update(cx, |v, cx| {
                v.search_query = "does-not-match".into();
                let input = v.search_input.clone();
                input.update(cx, |i, cx| i.set_value("does-not-match", window, cx));
                input
            });
            window.draw(cx).clear(cx);
            window.focus(&input.read(cx).focus_handle(cx), cx);
        });
        assert!(vcx.debug_bounds("settings-search-clear").is_some());
        press_card_key(&mut vcx, "tab");
        press_card_key(&mut vcx, "enter");
        vcx.update(|window, cx| {
            let v = view.read(cx);
            assert!(v.search_query.is_empty());
            assert!(v.search_input.read(cx).value().is_empty());
            assert!(v.search_input.read(cx).focus_handle(cx).is_focused(window));
        });
        assert!(vcx.debug_bounds("settings-search-clear").is_none());
    }

    #[gpui::test]
    fn sidebar_account_opens_lazy_settings_inside_view_shell(cx: &mut TestAppContext) {
        let (store, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.navigate_with_focus(ViewType::Settings, Some(ViewFocus::SettingsAccount), cx);
                });
                let router = crate::views::ViewRouter::with_all_routes();
                let shell = cx.new(|cx| {
                    ViewShell::new(
                        store.clone(),
                        move |store, window, cx| router.render_active(store, window, cx),
                        cx,
                    )
                });
                ViewShell::install_global(cx, &shell);

                (store, Root::new(shell, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        for _ in 0..3 {
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
        }
        vcx.update(|_, cx| {
            assert_eq!(store.read(cx).navigation.view_focus, None);
            assert!(!ViewShell::try_global(cx)
                .unwrap()
                .read(cx)
                .has_pending_anchor());
        });
    }

    #[gpui::test]
    fn settings_view_consumes_anchor_focus_and_highlights_target(cx: &mut TestAppContext) {
        let ((store, view), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| {
                    s.navigate_with_focus(ViewType::Settings, Some(ViewFocus::SettingsAccount), cx);
                });

                let st = store.clone();

                let v = cx.new(|cx| SettingsView::new(st, window, cx));

                ((store, v.clone()), Root::new(v, window, cx))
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
            assert!(view
                .read(cx)
                .network
                .read(cx)
                .account_anchor_top()
                .get()
                .is_some());
        });

        // A deep link while a page search hides the target clears the search and re-anchors.
        vcx.update(|window, cx| {
            view.update(cx, |v, cx| {
                v.search_query = "theme".to_string();
                v.search_input
                    .update(cx, |i, cx| i.set_value("theme".to_string(), window, cx));
            });
        });
        store.update(&mut vcx, |s, cx| {
            s.navigate_with_focus(ViewType::Settings, Some(ViewFocus::SettingsAffinity), cx);
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(v.active_anchor(), Some(SettingsAnchor::Affinity));
            assert!(v.search_query.is_empty());
            assert!(v.search_input.read(cx).value().is_empty());
            assert!(v.affinity_anchor_top.get().is_some());
            assert_eq!(store.read(cx).navigation.view_focus, None);
        });

        let all_match = filter_settings_sections("", Locale::ZhCn);
        assert!(all_match.any());
        let oauth_only = filter_settings_sections("oauth", Locale::EnUs);
        assert!(oauth_only.network);
        assert!(!oauth_only.appearance);
    }
}
