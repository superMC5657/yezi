//! 行内版本编辑器（`InlineVersionEditor`）。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::bare_input;
use crate::i18n::{t, Locale};
use crate::theme::YeziTheme;
use gpui::{
    div, px, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, Icon, Sizable as _};
use std::rc::Rc;

/// 行内编辑器以 `Esc` 退出编辑（不保存）。
pub fn is_escape_key(key: &str) -> bool {
    key.eq_ignore_ascii_case("escape")
}

type SaveVersionCb = Rc<dyn Fn(&str, &str, &mut Window, &mut App)>;
type CancelVersionCb = Rc<dyn Fn(&mut Window, &mut App)>;

/// 行内嵌版本编辑器（支持 Enter 保存、Esc/取消按钮退出）。
pub struct InlineVersionEditor {
    app_id: String,
    initial_version: String,
    input: Entity<InputState>,
    on_save: SaveVersionCb,
    on_cancel: CancelVersionCb,
    _sub: Subscription,
}

impl InlineVersionEditor {
    pub fn new(
        app_id: String,
        initial_version: String,
        on_save: impl Fn(&str, &str, &mut Window, &mut App) + 'static,
        on_cancel: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = Locale::current(cx);
        let init_clone = initial_version.clone();
        let input = cx.new(|cx| {
            let mut st = InputState::new(window, cx)
                .placeholder(t(locale, "installed.version_input_placeholder"));
            if !init_clone.is_empty() {
                st.set_value(init_clone, window, cx);
            }
            st
        });

        let sub = cx.subscribe_in(
            &input,
            window,
            |this, state, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    let val = state.read(cx).value().to_string();
                    this.commit(&val, window, cx);
                }
            },
        );

        input.update(cx, |s, cx| {
            s.focus_handle(cx).focus(window, cx);
        });

        Self {
            app_id,
            initial_version,
            input,
            on_save: Rc::new(on_save),
            on_cancel: Rc::new(on_cancel),
            _sub: sub,
        }
    }

    #[cfg(test)]
    pub(crate) fn draft(&self, cx: &App) -> SharedString {
        self.input.read(cx).value()
    }

    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    fn commit(&self, raw: &str, window: &mut Window, cx: &mut App) {
        let trimmed = raw.trim();
        if trimmed == self.initial_version.trim() {
            (self.on_cancel)(window, cx);
            return;
        }
        (self.on_save)(&self.app_id, trimmed, window, cx);
    }

    pub fn render_inline(&self, locale: Locale, theme: &YeziTheme, _cx: &App) -> gpui::AnyElement {
        let palette = &theme.palette;
        let input_entity = self.input.clone();
        let app_id = self.app_id.clone();
        let initial = self.initial_version.clone();
        let on_save = Rc::clone(&self.on_save);
        let on_cancel_save = Rc::clone(&self.on_cancel);
        let on_cancel_btn = Rc::clone(&self.on_cancel);
        let on_cancel_esc = Rc::clone(&self.on_cancel);

        let save_tip: SharedString = t(locale, "installed.save_version_tooltip").into();
        let cancel_tip: SharedString = t(locale, "common.cancel").into();

        h_flex()
            .id(SharedString::from(format!(
                "inline-ver-editor-{}",
                self.app_id
            )))
            .h(theme.control(18.0))
            .items_center()
            .gap(px(2.0))
            .pl(px(6.0))
            .pr(px(4.0))
            .rounded(theme.radii.xs)
            .bg(palette.bg_input)
            .border_1()
            .border_color(palette.border_highlight)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(move |ev, window, cx| {
                if is_escape_key(&ev.keystroke.key) {
                    cx.stop_propagation();
                    on_cancel_esc(window, cx);
                }
            })
            .child(
                div()
                    .debug_selector(|| "inline-version".into())
                    .w(px(112.0))
                    .flex()
                    .items_center()
                    .font_features(crate::components::count_badge::tabular_nums())
                    .child(
                        bare_input(&self.input, theme)
                            .xsmall()
                            .text_size(theme.typography.xs),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("ver-save-{}", self.app_id)))
                    .card_focus(palette.focus_ring, save_tip.clone())
                    .size(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radii.xs)
                    .text_color(palette.text_secondary)
                    .cursor_pointer()
                    .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
                    .tooltip(move |window, cx| Tooltip::new(save_tip.clone()).build(window, cx))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        let val = input_entity.read(cx).value().to_string();
                        let trimmed = val.trim();
                        if trimmed == initial.trim() {
                            on_cancel_save(window, cx);
                        } else {
                            on_save(&app_id, trimmed, window, cx);
                        }
                    })
                    .child(Icon::new(YeziIcon::Check).size(px(11.0))),
            )
            .child(
                div()
                    .id(SharedString::from(format!("ver-cancel-{}", self.app_id)))
                    .card_focus(palette.focus_ring, cancel_tip.clone())
                    .size(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radii.xs)
                    .text_color(palette.text_secondary)
                    .cursor_pointer()
                    .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
                    .tooltip(move |window, cx| Tooltip::new(cancel_tip.clone()).build(window, cx))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_cancel_btn(window, cx);
                    })
                    .child(Icon::new(YeziIcon::X).size(px(11.0))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_key_exits_editor() {
        assert!(is_escape_key("escape"));
        assert!(!is_escape_key("enter"));
    }
}
