//! 收录工作台左栏（`PendingListColumn`）：新增草稿按钮 + 当前分组条目列表。

use crate::assets::YeziIcon;
use crate::components::StatusTag;
use crate::i18n::{t, Locale};
use crate::stores::PendingBucket;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, ClickEvent, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use yezi_core::db::custom_apps::CustomAppEntry;

pub fn render_pending_list_column(
    entries: &[CustomAppEntry],
    bucket: PendingBucket,
    selected_id: Option<&str>,
    locale: Locale,
    theme: &YeziTheme,
    on_select: impl Fn(&str, &mut Window, &mut gpui::App) + 'static + Clone,
    on_new_draft: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let palette = &theme.palette;

    let badge_meta: Option<(&'static str, NoticeTone)> = match bucket {
        PendingBucket::Draft => None,
        PendingBucket::ToSubmit => Some(("pending.groups.to_submit", NoticeTone::Info)),
        PendingBucket::Submitted => Some(("pending.submitted_badge", NoticeTone::Info)),
        PendingBucket::Archived => Some(("pending.archived_badge", NoticeTone::Success)),
    };

    let rows: Vec<AnyElement> = entries
        .iter()
        .enumerate()
        .map(|(ix, entry)| {
            let entry_id = entry.id.clone();
            let is_selected = selected_id == Some(entry_id.as_str());
            let title = if entry.item.name.trim().is_empty() {
                entry_id.clone()
            } else {
                entry.item.name.clone()
            };
            let on_click = on_select.clone();

            div()
                .id(SharedString::from(format!("pending-list-row-{ix}")))
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(theme.radii.md)
                .border_1()
                .cursor_pointer()
                .border_color(if is_selected {
                    palette.border_nav_active
                } else {
                    palette.border_subtle
                })
                .bg(if is_selected {
                    palette.selection_bg
                } else {
                    palette.bg_card
                })
                .hover(|s| {
                    if is_selected {
                        s
                    } else {
                        s.bg(palette.bg_hover)
                    }
                })
                .on_click(move |_, window, cx| {
                    on_click(&entry_id, window, cx);
                })
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(4.0))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .text_size(theme.typography.sm)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(title),
                                )
                                .when_some(badge_meta, |this, (label_key, tone)| {
                                    this.child(StatusTag::new(t(locale, label_key)).tone(tone))
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .child(entry.id.clone()),
                        ),
                )
                .into_any_element()
        })
        .collect();

    v_flex()
        .id("pending-list-column")
        .w(px(250.0))
        .flex_shrink_0()
        .gap(px(8.0))
        .child(
            Button::new("pending-new-draft-btn")
                .primary()
                .small()
                .icon(Icon::new(YeziIcon::Plus).size(px(13.0)))
                .label(t(locale, "pending.new_draft"))
                .on_click(on_new_draft),
        )
        .child(v_flex().w_full().gap(px(6.0)).children(rows))
        .into_any_element()
}
