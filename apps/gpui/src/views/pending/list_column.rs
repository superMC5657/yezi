//! 收录工作台左栏（`PendingListColumn`）：当前分组条目列表与行内空态。

use crate::assets::YeziIcon;
use crate::components::{AppIconFrame, AppIconFrameSize};
use crate::i18n::{t, Locale};
use crate::stores::PendingBucket;
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, ClickEvent, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use yezi_core::db::custom_apps::CustomAppEntry;

/// 左栏条目的平台标识图标（按平台去重保序；空平台显示「其他」）。
#[cfg_attr(not(test), allow(dead_code))]
pub fn entry_platform_icons(platforms: &[String]) -> Vec<YeziIcon> {
    if platforms.is_empty() {
        return vec![YeziIcon::PlatformOther];
    }
    let mut out: Vec<YeziIcon> = Vec::new();
    for raw in platforms {
        let icon = YeziIcon::for_platform(raw);
        if !out.contains(&icon) {
            out.push(icon);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn render_pending_list_column(
    entries: &[CustomAppEntry],
    bucket: PendingBucket,
    total_in_bucket: usize,
    platform_empty: bool,
    selected_id: Option<&str>,
    locale: Locale,
    theme: &YeziTheme,
    on_select: impl Fn(&str, &mut Window, &mut gpui::App) + 'static + Clone,
    on_reset_platform: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let palette = &theme.palette;

    if entries.is_empty() {
        let hidden_by_platform = platform_empty || total_in_bucket > 0;
        let title_key = if hidden_by_platform {
            "pending.platform_empty_title"
        } else {
            match bucket {
                PendingBucket::Draft => "pending.group_empty.draft.title",
                PendingBucket::ToSubmit => "pending.group_empty.to_submit.title",
                PendingBucket::Submitted => "pending.group_empty.submitted.title",
                PendingBucket::Archived => "pending.group_empty.archived.title",
            }
        };

        return v_flex()
            .id("pending-list-column")
            .w(px(240.0))
            .flex_shrink_0()
            .child(
                v_flex()
                    .w_full()
                    .py(px(32.0))
                    .px(px(16.0))
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .rounded(theme.radii.sm)
                    .bg(palette.bg_input)
                    .border_1()
                    .border_dashed()
                    .border_color(palette.border_subtle)
                    .child(
                        div().opacity(0.5).child(
                            Icon::new(YeziIcon::Inbox)
                                .size(px(22.0))
                                .text_color(palette.text_tertiary),
                        ),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_secondary)
                            .child(t(locale, title_key).to_string()),
                    )
                    .when(hidden_by_platform, |this| {
                        this.child(
                            div()
                                .text_center()
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .child(t(locale, "pending.platform_empty_desc").to_string()),
                        )
                        .child(
                            div().mt(px(4.0)).child(
                                Button::new("pending-inline-reset-platform")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .label(t(locale, "pending.platform_empty_reset"))
                                    .on_click(on_reset_platform),
                            ),
                        )
                    }),
            )
            .into_any_element();
    }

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
            let desc = if locale == Locale::EnUs {
                entry
                    .item
                    .description_en
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(entry.item.description.trim())
            } else {
                entry.item.description.trim()
            };
            let has_desc = !desc.is_empty();
            let desc_text = if has_desc {
                desc.to_string()
            } else {
                t(locale, "trends.no_desc").to_string()
            };
            let on_click = on_select.clone();
            let icon = AppIconFrame::new(title.clone())
                .app_id(entry.id.clone())
                .size(AppIconFrameSize::Sm)
                .selected(is_selected)
                .icon_source(&entry.item.icon);
            let pr_url = entry
                .pr_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);

            h_flex()
                .id(SharedString::from(format!("pending-list-row-{ix}")))
                .relative()
                .w_full()
                .items_start()
                .gap(px(8.0))
                .py(px(8.0))
                .pl(px(12.0))
                .pr(px(8.0))
                .rounded(theme.radii.sm)
                .border_1()
                .cursor_pointer()
                .border_color(if is_selected {
                    palette.border_highlight
                } else {
                    palette.border_subtle
                })
                .bg(if is_selected {
                    palette.bg_nav_active
                } else {
                    palette.bg_card
                })
                .hover(|s| {
                    if is_selected {
                        s
                    } else {
                        s.bg(palette.bg_card_hover)
                    }
                })
                .on_click(move |_, window, cx| {
                    on_click(&entry_id, window, cx);
                })
                .when(is_selected, |this| {
                    this.child(
                        div()
                            .absolute()
                            .left(px(3.0))
                            .top(px(8.0))
                            .bottom(px(8.0))
                            .w(px(2.5))
                            .rounded(px(2.0))
                            .bg(palette.text_primary),
                    )
                })
                .child(div().mt(px(1.0)).flex_shrink_0().child(icon))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(theme.typography.base)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(title),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .child(entry.id.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(theme.typography.xs)
                                .when(has_desc, |s| s.text_color(palette.text_secondary))
                                .when(!has_desc, |s| s.text_color(palette.text_tertiary).italic())
                                .child(desc_text),
                        )
                        .when_some(pr_url, |this, url| {
                            let open_url = url.clone();
                            this.child(
                                h_flex()
                                    .id(SharedString::from(format!("pending-pr-link-{ix}")))
                                    .mt(px(4.0))
                                    .w_full()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_secondary)
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(palette.text_primary).underline())
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        crate::utils::external::open_external_url(&open_url, cx);
                                    })
                                    .child(Icon::new(YeziIcon::Link2).size(px(11.0)))
                                    .child(div().flex_1().min_w_0().truncate().child(url)),
                            )
                        }),
                )
                .into_any_element()
        })
        .collect();

    v_flex()
        .id("pending-list-column")
        .w(px(240.0))
        .flex_shrink_0()
        .gap(px(6.0))
        .children(rows)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_icons_dedupe_and_fallback_to_other() {
        let platforms = vec![
            "windows".to_string(),
            "Windows".to_string(),
            "android".to_string(),
        ];
        assert_eq!(
            entry_platform_icons(&platforms),
            vec![YeziIcon::PlatformWindows, YeziIcon::PlatformAndroid]
        );
        assert_eq!(entry_platform_icons(&[]), vec![YeziIcon::PlatformOther]);
    }
}
