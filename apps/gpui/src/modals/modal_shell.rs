//! 标准模态弹窗卡片框（`ModalShell`）：遵循 Linear D4 表面层级、hairline 边框、克制阴影与统一 header / scrollable body / footer 结构。

use crate::assets::YeziIcon;
use crate::i18n::{t, Locale};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, App, ClickEvent, ElementId,
    FocusHandle, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::rc::Rc;

/// 弹窗叠放层级（`sub < base < confirm < top`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum ModalLayer {
    Sub = 0,
    #[default]
    Base = 1,
    Confirm = 2,
    Top = 3,
}

type CloseCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 统一模态弹窗卡片外壳：提供标题栏（含可选副标题、头部附加区与关闭按钮）、可滚动内容区以及可选固定页脚。
#[derive(IntoElement)]
pub struct ModalShell {
    id: ElementId,
    max_width: Pixels,
    max_height: Option<Pixels>,
    padding: Option<Pixels>,
    title: Option<SharedString>,
    subtitle: Option<SharedString>,
    header_extra: Option<AnyElement>,
    custom_header: Option<AnyElement>,
    body: Option<AnyElement>,
    scrollable_body: bool,
    footer: Option<AnyElement>,
    footer_notice: Option<AnyElement>,
    show_close_button: bool,
    close_tooltip: Option<SharedString>,
    on_close: Option<CloseCallback>,
    focus_handle: Option<FocusHandle>,
}

impl ModalShell {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            max_width: px(760.0),
            max_height: Some(px(680.0)),
            padding: None,
            title: None,
            subtitle: None,
            header_extra: None,
            custom_header: None,
            body: None,
            scrollable_body: true,
            footer: None,
            footer_notice: None,
            show_close_button: true,
            close_tooltip: None,
            on_close: None,
            focus_handle: None,
        }
    }

    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = width;
        self
    }

    pub fn max_height(mut self, height: Option<Pixels>) -> Self {
        self.max_height = height;
        self
    }

    pub fn padding(mut self, pad: Pixels) -> Self {
        self.padding = Some(pad);
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn header_extra(mut self, extra: impl IntoElement) -> Self {
        self.header_extra = Some(extra.into_any_element());
        self
    }

    pub fn custom_header(mut self, header: impl IntoElement) -> Self {
        self.custom_header = Some(header.into_any_element());
        self
    }

    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }

    pub fn scrollable_body(mut self, scrollable: bool) -> Self {
        self.scrollable_body = scrollable;
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub fn footer_notice(mut self, notice: impl IntoElement) -> Self {
        self.footer_notice = Some(notice.into_any_element());
        self
    }

    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    pub fn close_tooltip(mut self, tip: impl Into<SharedString>) -> Self {
        self.close_tooltip = Some(tip.into());
        self
    }

    pub fn on_close(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }
}

impl RenderOnce for ModalShell {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let locale = Locale::current(cx);
        let close_tip: SharedString = self
            .close_tooltip
            .unwrap_or_else(|| t(locale, "titlebar.close").into());
        let is_dark = theme.is_dark();

        let viewport = window.viewport_size();
        let avail_w = (f32::from(viewport.width) - 40.0).max(320.0);
        let avail_h = (f32::from(viewport.height) - 48.0).max(260.0);
        let card_w = f32::from(self.max_width).min(avail_w);
        let card_max_h = self
            .max_height
            .map(|h| f32::from(h).min(avail_h))
            .unwrap_or(avail_h);

        let has_custom_header = self.custom_header.is_some();
        let has_default_header =
            self.title.is_some() || self.header_extra.is_some() || self.show_close_button;
        let has_footer = self.footer.is_some() || self.footer_notice.is_some();

        let close_btn = self.show_close_button.then(|| {
            let on_close = self.on_close.clone();
            let tip = close_tip.clone();
            Button::new((self.id.clone(), "close"))
                .ghost()
                .xsmall()
                .compact()
                .min_w(theme.space(24.))
                .min_h(theme.space(24.))
                .icon(Icon::new(YeziIcon::X).size(theme.space(14.0)))
                .tooltip(tip)
                .on_click(move |ev, window, cx| {
                    if let Some(cb) = &on_close {
                        cb(ev, window, cx);
                    }
                })
        });

        let top_highlight = is_dark.then(|| {
            div()
                .h(px(1.0))
                .w_full()
                .flex_shrink_0()
                .bg(palette.border_highlight.alpha(0.35))
        });

        let body_id = body_scroll_id(&self.id);
        v_flex()
            .id(self.id)
            .when_some(self.focus_handle, |this, handle| this.track_focus(&handle))
            .w(px(card_w))
            .max_h(px(card_max_h))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_default)
            .bg(palette.bg_card)
            .shadow_lg()
            .overflow_hidden()
            // 阻止面板内部按下/点击穿透到遮罩层（避免在内容区拖选松手或点击按钮关闭弹窗）
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            })
            .when_some(top_highlight, |this, bar| this.child(bar))
            .when_some(self.custom_header, |this, header| {
                this.child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(palette.border_subtle)
                        .child(header),
                )
            })
            .when(!has_custom_header && has_default_header, |this| {
                let pad = self.padding.unwrap_or(px(18.0));
                this.child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .px(pad)
                        .py(px(14.0))
                        .gap(px(12.0))
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(palette.border_subtle)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .when_some(self.title, |col, title| {
                                    col.child(
                                        div()
                                            .truncate()
                                            .text_color(palette.text_primary)
                                            .text_size(theme.typography.lg)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .line_height(relative(1.3))
                                            .child(title),
                                    )
                                })
                                .when_some(self.subtitle, |col, sub| {
                                    col.child(
                                        div()
                                            .text_color(palette.text_secondary)
                                            .text_size(theme.typography.sm)
                                            .line_height(relative(1.4))
                                            .child(sub),
                                    )
                                }),
                        )
                        .when_some(self.header_extra, |row, extra| row.child(extra))
                        .when_some(close_btn, |row, btn| row.child(btn)),
                )
            })
            .when_some(self.body, |this, body| {
                if self.scrollable_body {
                    let pad = self.padding.unwrap_or(px(18.0));
                    this.child(
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .p(pad)
                            .overflow_y_scrollbar()
                            .id(body_id)
                            .child(body),
                    )
                } else {
                    let pad = self.padding.unwrap_or(px(18.0));
                    this.child(
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_hidden()
                            .p(pad)
                            .child(body),
                    )
                }
            })
            .when(has_footer, |this| {
                let has_notice = self.footer_notice.is_some();
                let pad = self.padding.unwrap_or(px(18.0));
                this.child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .px(pad)
                        .flex_wrap()
                        .min_h(theme.control(50.0))
                        .py(theme.space(12.0))
                        .gap(theme.space(10.0))
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.card_bg_subtle)
                        .when_some(self.footer_notice, |row, notice| {
                            row.child(div().flex_1().min_w_0().child(notice))
                        })
                        .when_some(self.footer, |row, footer| {
                            if has_notice {
                                row.child(footer)
                            } else {
                                // 无提示槽时页脚独占整行，`.w_full()` 的页脚按钮组不被空占位挤压
                                row.child(div().flex_1().min_w_0().child(footer))
                            }
                        }),
                )
            })
    }
}

/// 每个弹窗实例的滚动体 `ElementId` 派生自外壳 id，避免不同弹窗共享滚动状态。
fn body_scroll_id(shell_id: &ElementId) -> ElementId {
    ElementId::from((shell_id.clone(), "body"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_scroll_id_is_unique_per_shell() {
        let a = body_scroll_id(&ElementId::from("app-detail"));
        let b = body_scroll_id(&ElementId::from("collection-preview"));
        assert_ne!(a, b);
        assert_eq!(a, body_scroll_id(&ElementId::from("app-detail")));
    }
}
