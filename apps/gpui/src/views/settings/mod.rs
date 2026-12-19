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
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, ViewFocus, ViewType};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_REGULAR, FONT_WEIGHT_SEMIBOLD};
use crate::views::ViewShell;
use affinity_privacy::{matches_affinity_search, AffinityPrivacySection};
use appearance::{matches_appearance_search, AppearanceSection};
use data_backup::{matches_data_backup_search, DataBackupSection};
use gpui::Focusable as _;
use gpui::{
    div, prelude::FluentBuilder as _, px, transparent_black, AnyElement, App, AppContext as _,
    ClickEvent, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Icon};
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

/// `.settings-section`: 外置 11px eyebrow + 齐边无内边距卡片（暗色用 `border_default`，浅色用 `border_subtle` + `shadow_2xs`）。
pub(super) fn settings_section(
    id: &'static str,
    eyebrow: impl Into<SharedString>,
    highlighted: bool,
    theme: &YeziTheme,
    card_content: impl IntoElement,
) -> AnyElement {
    let palette = &theme.palette;
    let border = if highlighted {
        palette.border_nav_active
    } else if theme.is_dark() {
        palette.border_default
    } else {
        palette.border_subtle
    };
    v_flex()
        .id(id)
        .w_full()
        .gap(px(8.0))
        .child(
            div()
                .pl(px(2.0))
                .text_size(theme.typography.xs)
                .font_weight(FONT_WEIGHT_SEMIBOLD)
                .text_color(palette.text_tertiary)
                .child(eyebrow.into()),
        )
        .child(
            v_flex()
                .w_full()
                .overflow_hidden()
                .rounded(theme.radii.lg)
                .border_1()
                .border_color(border)
                .bg(palette.bg_card)
                .when(!theme.is_dark(), |s| s.shadow_2xs())
                .child(card_content),
        )
        .into_any_element()
}

/// 水平 `.settings-row`（min-h 44px, 8px 16px, gap 16px, hover bg_hover, 非末行底分隔线）。
pub(super) fn settings_row(is_last: bool, theme: &YeziTheme) -> gpui::Div {
    let palette = &theme.palette;
    h_flex()
        .w_full()
        .min_h(theme.control(44.0))
        .px(px(16.0))
        .py(px(8.0))
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap(px(16.0))
        .hover(|s| s.bg(palette.bg_hover))
        .when(!is_last, |s| {
            s.border_b_1().border_color(palette.border_subtle)
        })
}

/// 垂直 `.settings-row`（min-h 44px, 8px 16px, hover bg_hover, 非末行底分隔线）。
pub(super) fn settings_col_row(is_last: bool, gap_px: f32, theme: &YeziTheme) -> gpui::Div {
    let palette = &theme.palette;
    v_flex()
        .w_full()
        .min_h(theme.control(44.0))
        .px(px(16.0))
        .py(px(8.0))
        .gap(px(gap_px))
        .hover(|s| s.bg(palette.bg_hover))
        .when(!is_last, |s| {
            s.border_b_1().border_color(palette.border_subtle)
        })
}

/// `.settings-row` 主标题（13px, 510, text_primary）。
pub(super) fn settings_row_label(text: impl Into<SharedString>, theme: &YeziTheme) -> gpui::Div {
    div()
        .text_size(theme.typography.base)
        .font_weight(FONT_WEIGHT_MEDIUM)
        .text_color(theme.palette.text_primary)
        .child(text.into())
}

/// `.btn-fluent.btn-fill.btn-compact`（28px 无边框 `bg_fill_control` 紧凑填充按钮）。
pub(super) fn settings_fill_button(
    id: impl Into<ElementId>,
    icon: Option<YeziIcon>,
    label: impl Into<SharedString>,
    disabled: bool,
    theme: &YeziTheme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    settings_fill_button_ext(id, icon, label, None, disabled, theme, on_click)
}

/// 带尾部节点（`CountBadge` 或右侧图标）的 `.btn-fluent.btn-fill.btn-compact`。
pub(super) fn settings_fill_button_ext(
    id: impl Into<ElementId>,
    icon: Option<YeziIcon>,
    label: impl Into<SharedString>,
    suffix: Option<AnyElement>,
    disabled: bool,
    theme: &YeziTheme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let palette = &theme.palette;
    let id = id.into();
    let label = label.into();
    h_flex()
        .debug_selector(|| id.to_string())
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .flex_shrink_0()
        .h(theme.control(28.0))
        .px(px(8.0))
        .gap(px(4.0))
        .items_center()
        .justify_center()
        .rounded(theme.radii.sm)
        .bg(palette.bg_fill_control)
        .border_1()
        .border_color(transparent_black())
        .text_size(theme.typography.sm)
        .font_weight(FONT_WEIGHT_MEDIUM)
        .text_color(palette.text_secondary)
        .whitespace_nowrap()
        .when(disabled, |s| s.opacity(0.45))
        .when(!disabled, |s| {
            // A focused element turns Enter/Space into a keyboard click on `on_click`.
            s.tab_index(0)
                .focus_visible(|f| f.border_color(palette.brand_primary))
                .cursor_pointer()
                .hover(|h| {
                    h.bg(palette.bg_fill_control_hover)
                        .text_color(palette.text_primary)
                })
                .on_click(on_click)
        })
        .when_some(icon, |this, ic| this.child(Icon::new(ic).size(px(13.0))))
        .child(label)
        .when_some(suffix, |this, el| this.child(el))
        .into_any_element()
}

/// `.settings-group .settings-input`（28px 无边框 `bg_fill_control` 填充输入框）。
pub(super) fn settings_input_box(input: &Entity<InputState>, theme: &YeziTheme) -> AnyElement {
    settings_input_box_ext(Input::new(input), theme)
}

fn settings_input_box_ext(input: Input, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    h_flex()
        .flex_1()
        .min_w_0()
        .h(theme.control(28.0))
        .px(px(8.0))
        .items_center()
        .rounded(theme.radii.sm)
        .bg(palette.bg_fill_control)
        .border_1()
        .border_color(transparent_black())
        .hover(|s| s.bg(palette.bg_fill_control_hover))
        .text_size(theme.typography.sm)
        .child(input.appearance(false).cleanable(false))
        .into_any_element()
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
        let sub_store = cx.observe_in(&app_store, window, |this, _, window, cx| {
            this.consume_navigation_focus(window, cx);
            cx.notify();
        });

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
            _subscriptions: subs,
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

        v_flex()
            .id("settings-view")
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .mt(px(4.0))
                    .mb(px(20.0))
                    .pb(px(12.0))
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_REGULAR)
                                    .text_color(palette.text_tertiary)
                                    .child(t(locale, "nav.items.settings").to_string()),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .text_color(palette.text_tertiary)
                                    .opacity(0.5)
                                    .child("/"),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.md)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "settings.general_preferences").to_string()),
                            ),
                    )
                    .child(
                        h_flex()
                            .w(px(200.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .gap(px(6.0))
                            .items_center()
                            .rounded(theme.radii.sm)
                            .bg(palette.bg_fill_control)
                            .border_1()
                            .border_color(transparent_black())
                            .hover(|s| s.bg(palette.bg_fill_control_hover))
                            .child(
                                Icon::new(YeziIcon::Search)
                                    .size(px(12.0))
                                    .text_color(palette.text_tertiary),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(theme.typography.sm)
                                    .child(
                                        Input::new(&self.search_input)
                                            .appearance(false)
                                            .cleanable(false),
                                    ),
                            )
                            .when(!self.search_query.is_empty(), |this| {
                                this.child(
                                    div()
                                        .id("settings-search-clear")
                                        .debug_selector(|| "settings-search-clear".into())
                                        .role(gpui::Role::Button)
                                        .aria_label(t(locale, "settings.search_clear"))
                                        .tab_index(0)
                                        .focus_visible(|style| {
                                            style
                                                .bg(palette.bg_hover)
                                                .text_color(palette.text_primary)
                                        })
                                        .p(px(2.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(theme.radii.xs)
                                        .text_color(palette.text_tertiary)
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(palette.bg_hover).text_color(palette.text_primary)
                                        })
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.clear_search(window, cx);
                                            window.focus(
                                                &this.search_input.read(cx).focus_handle(cx),
                                                cx,
                                            );
                                        }))
                                        .child(Icon::new(YeziIcon::X).size(px(12.0))),
                                )
                            }),
                    ),
            )
            .when(visible.any(), |this| {
                this.child(v_flex().w_full().gap(px(24.0)).children(sections))
            })
            .when(!visible.any(), |this| {
                this.child(
                    div()
                        .w_full()
                        .py(px(40.0))
                        .text_center()
                        .text_size(theme.typography.base)
                        .text_color(palette.text_tertiary)
                        .child(t(locale, "settings.search_no_results").to_string()),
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
    fn fill_buttons_take_keyboard_focus_and_skip_disabled(cx: &mut TestAppContext) {
        use crate::components::app_card::press_card_key;
        use std::cell::RefCell;
        use std::rc::Rc;

        struct Buttons(Rc<RefCell<Vec<&'static str>>>);
        impl Render for Buttons {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let theme = YeziTheme::global(cx).clone();
                h_flex().children([("first", false), ("disabled", true), ("last", false)].map(
                    |(id, disabled)| {
                        let events = self.0.clone();
                        settings_fill_button(id, None, id, disabled, &theme, move |_, _, _| {
                            events.borrow_mut().push(id)
                        })
                    },
                ))
            }
        }
        let events = Rc::new(RefCell::new(Vec::new()));
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let v = cx.new(|_| Buttons(events.clone()));
            Root::new(v, window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        for (navigation, key) in [("tab", "enter"), ("tab", "space"), ("shift-tab", "space")] {
            press_card_key(&mut vcx, navigation);
            press_card_key(&mut vcx, key);
        }
        assert_eq!(*events.borrow(), ["first", "last", "first"]);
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
