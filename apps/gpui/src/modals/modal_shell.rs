//! 标准模态弹窗卡片框（`ModalShell`）：遵循 D4 表面层级、12px 对话框圆角、hairline 边框与统一 header / scrollable body / footer 结构。
//! 宽高只在这里按 `[layout]` 计算，规则见 `docs/guides/layout.md`；弹窗自己只选宽度档，以及高度随内容还是撑满。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{layout, status_icon};
use crate::i18n::{t, Locale};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, transparent_black, AnyElement, App, ClickEvent,
    Div, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, RenderOnce, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window,
};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex};
use std::rc::Rc;

pub use yezi_core::config::ModalSize;

/// 弹窗叠放层级（`sub < base < confirm < top`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum ModalLayer {
    Sub = 0,
    #[default]
    Base = 1,
    Confirm = 2,
    Top = 3,
}

/// 内容区四周、页眉与页脚两侧的留白，标准像素。
pub(crate) const MODAL_PADDING: f32 = 20.0;

/// 弹窗在当前窗口里的实际宽度。
pub(crate) fn modal_width(size: ModalSize, window: &Window, theme: &YeziTheme) -> Pixels {
    theme.space(layout().modal_width(size, theme.standard(window.viewport_size().width)))
}

/// 弹窗在当前窗口里的最大高度。
fn modal_max_height(window: &Window, theme: &YeziTheme) -> Pixels {
    theme.space(layout().modal_max_height(theme.standard(window.viewport_size().height)))
}

/// 弹窗头部 28×28px 图标按钮。`label` 同时用作悬停提示和读屏名称；停用时 Tab 跳过它。
pub fn modal_icon_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: YeziIcon,
    icon_color: Hsla,
    disabled: bool,
    theme: &YeziTheme,
) -> Stateful<Div> {
    let palette = &theme.palette;
    let label = label.into();
    div()
        .id(id.into())
        .card_focus(palette.focus_ring, label.clone())
        .tab_stop(!disabled)
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        .w(theme.space(28.0))
        .h(theme.space(28.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.radii.sm)
        .border_1()
        .border_color(transparent_black())
        .text_color(icon_color)
        .when(disabled, |s| s.opacity(0.45).cursor_default())
        .when(!disabled, |s| {
            s.cursor_pointer().hover(|h| {
                h.bg(palette.bg_hover)
                    .border_color(palette.border_subtle)
                    .text_color(palette.text_primary)
            })
        })
        .child(status_icon(icon, theme.space(14.0), None))
}

type CloseCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 统一模态弹窗卡片外壳：提供标题栏（含可选副标题、头部附加区与关闭按钮）、可滚动内容区以及可选固定页脚。
#[derive(IntoElement)]
pub struct ModalShell {
    id: ElementId,
    size: ModalSize,
    fill_height: bool,
    flush: bool,
    icon: Option<AnyElement>,
    title: Option<SharedString>,
    subtitle: Option<SharedString>,
    header_extra: Option<AnyElement>,
    custom_header: Option<AnyElement>,
    body: Option<AnyElement>,
    scrollable_body: bool,
    footer: Option<AnyElement>,
    footer_notice: Option<AnyElement>,
    show_close_button: bool,
    close_disabled: bool,
    close_tooltip: Option<SharedString>,
    on_close: Option<CloseCallback>,
    focus_handle: Option<FocusHandle>,
}

impl ModalShell {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            size: ModalSize::default(),
            fill_height: false,
            flush: false,
            icon: None,
            title: None,
            subtitle: None,
            header_extra: None,
            custom_header: None,
            body: None,
            scrollable_body: true,
            footer: None,
            footer_notice: None,
            show_close_button: true,
            close_disabled: false,
            close_tooltip: None,
            on_close: None,
            focus_handle: None,
        }
    }

    pub fn size(mut self, size: ModalSize) -> Self {
        self.size = size;
        self
    }

    /// 始终占满最大高度，用于会筛选、切换或陆续加载的内容，避免弹窗忽高忽低。默认高度随内容。
    pub fn fill_height(mut self) -> Self {
        self.fill_height = true;
        self
    }

    /// 内容区不留白，由弹窗自己排布分区。
    pub fn flush(mut self) -> Self {
        self.flush = true;
        self
    }

    /// 标题左侧的大图标。
    pub fn icon(mut self, icon: impl IntoElement) -> Self {
        self.icon = Some(icon.into_any_element());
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

    pub fn close_disabled(mut self, disabled: bool) -> Self {
        self.close_disabled = disabled;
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

        let max_height = modal_max_height(window, theme);

        let has_custom_header = self.custom_header.is_some();
        let has_default_header =
            self.title.is_some() || self.header_extra.is_some() || self.show_close_button;
        let has_footer = self.footer.is_some() || self.footer_notice.is_some();

        let close_btn = self.show_close_button.then(|| {
            let on_close = self.on_close.clone();
            let disabled = self.close_disabled;
            modal_icon_button(
                (self.id.clone(), "close"),
                close_tip,
                YeziIcon::X,
                palette.text_secondary,
                disabled,
                theme,
            )
            .when(!disabled, |b| {
                b.on_click(move |ev, window, cx| {
                    if let Some(cb) = &on_close {
                        cb(ev, window, cx);
                    }
                })
            })
        });

        let body_id = body_scroll_id(&self.id);
        let inset = theme.space(MODAL_PADDING);
        let pad = if self.flush { px(0.0) } else { inset };
        v_flex()
            .id(self.id)
            .debug_selector(|| "modal-shell".into())
            .when_some(self.focus_handle, |this, handle| this.track_focus(&handle))
            .w(modal_width(self.size, window, theme))
            .max_h(max_height)
            .when(self.fill_height, |this| this.h(max_height))
            .rounded(theme.radii.dialog)
            .border_1()
            .border_color(palette.shadow_modal_ring)
            .bg(palette.bg_card)
            .shadow_lg()
            .overflow_hidden()
            // 不在弹窗外壳吞掉 MouseDown 冒泡，也不使用 occlude() 阻断父层导航键命中，
            // 保证弹窗内 TextView 可接入窗口级文本划选，且 ModalHost 可继续处理侧键返回。
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            })
            // 页眉与页脚不铺底色：GPUI 只按矩形裁剪，带底色的子元素会盖住外壳的圆角。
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
                this.child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .px(inset)
                        .py(theme.space(16.0))
                        .gap(theme.space(12.0))
                        .items_start()
                        .justify_between()
                        .border_b_1()
                        .border_color(palette.border_subtle)
                        .when(self.icon.is_some(), |header| header.items_center())
                        .children(self.icon)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .when_some(self.title, |col, title| {
                                    col.child(
                                        div()
                                            .truncate()
                                            .text_color(palette.text_primary)
                                            .text_size(theme.typography.lg)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .line_height(theme.control(28.0))
                                            .child(title),
                                    )
                                })
                                .when_some(self.subtitle, |col, sub| {
                                    col.child(
                                        div()
                                            .text_color(palette.text_secondary)
                                            .text_size(theme.typography.sm)
                                            .line_height(relative(1.5))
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
                this.child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .px(inset)
                        .py(theme.space(12.0))
                        .flex_wrap()
                        .gap(theme.space(8.0))
                        .items_center()
                        .justify_between()
                        .border_t_1()
                        .border_color(palette.border_subtle)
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
