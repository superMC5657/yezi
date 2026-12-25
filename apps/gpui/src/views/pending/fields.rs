//! 收录弹窗里表单的排版：标签在上、控件在下，一行放一个或两个等宽字段，可收起的一组字段。
//! 控件统一为 [`FORM_CONTROL_HEIGHT`](crate::components::controls::FORM_CONTROL_HEIGHT) 高，
//! 左右边缘都落在弹窗内边距与中线上。

use crate::assets::YeziIcon;
use crate::components::settings_row::{SettingsField, SettingsHint};
use crate::components::{FeedbackEntry, InlineNotice, RevealOnFocus as _};
use crate::i18n::{t, Locale};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, ClickEvent, Div, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window,
};
use gpui_component::input::InputState;
use gpui_component::{h_flex, v_flex, Icon};

/// 弹窗里的操作结果。
pub(super) fn dialog_notice(notice: &FeedbackEntry) -> Div {
    div()
        .debug_selector(|| "pending-dialog-notice".into())
        .min_w_0()
        .child(InlineNotice::new(notice.tone, notice.text.clone()))
}

/// 只填一项内容的弹窗正文：弹窗标题与占位文字已说明要填什么，不再显示标签，`title` 只作读屏文本。
/// 操作结果显示在输入框下方。
pub(super) fn single_field_body(
    input: &Entity<InputState>,
    title: &'static str,
    readonly: bool,
    notice: Option<&FeedbackEntry>,
    locale: Locale,
    theme: &YeziTheme,
) -> Div {
    let control = SettingsField::new(input, t(locale, title))
        .form()
        .readonly(readonly)
        .into_any_element();
    v_flex()
        .w_full()
        .min_w_0()
        .gap(theme.space(6.0))
        .child(control_slot(title, control))
        .children(notice.map(dialog_notice))
}

/// 控件所在的一行，测试据此定位输入框。
fn control_slot(title: &'static str, control: AnyElement) -> Div {
    div()
        .debug_selector(move || format!("input:{title}"))
        .w_full()
        .min_w_0()
        .child(control)
}

/// 一组字段，行距与列距相同。
pub(super) fn field_group(theme: &YeziTheme) -> Div {
    v_flex().w_full().gap(theme.space(16.0))
}

/// 两个等宽字段并排。
pub(super) fn field_pair(left: Div, right: Div, theme: &YeziTheme) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap(theme.space(16.0))
        .child(left.flex_1())
        .child(right.flex_1())
}

/// 一个字段：标签、控件，校验问题显示在控件下方。
pub(super) fn form_field(
    title: &'static str,
    hint: Option<&'static str>,
    control: Option<AnyElement>,
    error: Option<&'static str>,
    locale: Locale,
    theme: &YeziTheme,
) -> Div {
    v_flex()
        .debug_selector(move || format!("field:{title}"))
        .w_full()
        .min_w_0()
        .gap(theme.space(6.0))
        .child(
            h_flex()
                .gap(px(6.0))
                .text_size(theme.typography.sm)
                .font_weight(FONT_WEIGHT_MEDIUM)
                .text_color(theme.palette.text_secondary)
                .child(t(locale, title).to_string())
                .when_some(hint, |label, hint| {
                    label.child(SettingsHint::new(t(locale, hint).to_string()))
                }),
        )
        .children(control.map(|control| control_slot(title, control)))
        .when_some(error, |field, key| {
            field.child(
                div()
                    .debug_selector(move || format!("error:{title}"))
                    .text_size(theme.typography.sm)
                    .text_color(theme.palette.status_danger)
                    .child(t(locale, key).to_string()),
            )
        })
}

/// 可收起的一组字段的标题，整行可点，上方一条与内容等宽的分隔线。
pub(super) fn section_toggle(
    id: &'static str,
    title: &'static str,
    open: bool,
    locale: Locale,
    theme: &YeziTheme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let palette = &theme.palette;
    let (hover, focus) = (palette.text_primary, palette.focus_ring);
    let title = t(locale, title).to_string();
    h_flex()
        .debug_selector(move || id.to_string())
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(title.clone())
        .aria_expanded(open)
        .w_full()
        .h(theme.control(48.0))
        .justify_between()
        .border_t_1()
        .border_color(palette.border_subtle)
        .text_size(theme.typography.base)
        .font_weight(FONT_WEIGHT_MEDIUM)
        .text_color(if open {
            palette.text_primary
        } else {
            palette.text_secondary
        })
        .cursor_pointer()
        .hover(move |style| style.text_color(hover))
        .focusable()
        .tab_index(0)
        .focus_visible(move |style| style.border_color(focus))
        .on_click(on_click)
        .child(title)
        .child(
            Icon::new(if open {
                YeziIcon::ChevronUp
            } else {
                YeziIcon::ChevronDown
            })
            .size(theme.space(16.0)),
        )
        .reveal_on_focus()
}
