//! 收录实时预览栏（`PendingPreviewLane`，支持折叠/展开）。

use crate::assets::YeziIcon;
use crate::components::{AppIconFrame, AppIconFrameSize, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::is_remote_http_url;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, ClickEvent, InteractiveElement as _,
    IntoElement, ParentElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, IconName, Sizable as _};
use yezi_core::github::models::CatalogItem;

pub fn render_pending_preview_lane(
    item: &CatalogItem,
    collapsed: bool,
    locale: Locale,
    theme: &YeziTheme,
    on_toggle_collapse: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let palette = &theme.palette;
    if collapsed {
        return v_flex()
            .id("pending-preview-lane-collapsed")
            .flex_shrink_0()
            .p(px(10.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
            .items_center()
            .child(
                Button::new("pending-preview-expand")
                    .ghost()
                    .xsmall()
                    .compact()
                    .icon(Icon::new(IconName::ChevronLeft).size(px(13.0)))
                    .tooltip(t(locale, "pending.preview.expand"))
                    .on_click(on_toggle_collapse),
            )
            .into_any_element();
    }

    let name = if item.name.trim().is_empty() {
        t(locale, "pending.preview.empty_name").to_string()
    } else {
        item.name.clone()
    };
    let id = if item.id.trim().is_empty() {
        t(locale, "pending.preview.empty_id").to_string()
    } else {
        item.id.clone()
    };
    let cat_display = if !item.category_name.trim().is_empty() {
        item.category_name.clone()
    } else if !item.category.trim().is_empty() {
        item.category.clone()
    } else {
        t(locale, "pending.preview.empty_category").to_string()
    };
    let license_display = if item.license.trim().is_empty() {
        t(locale, "pending.preview.empty_license").to_string()
    } else {
        item.license.clone()
    };
    let platforms_display = if item.platforms.is_empty() {
        t(locale, "pending.preview.empty_platforms").to_string()
    } else {
        item.platforms.join(", ")
    };
    let homepage_display = item
        .homepage
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| t(locale, "pending.preview.empty_homepage").to_string());

    let mut icon = AppIconFrame::new(item.name.clone())
        .size(AppIconFrameSize::Lg);
    if is_remote_http_url(&item.icon) {
        icon = icon.remote_url_hint(item.icon.clone());
    }

    v_flex()
        .id("pending-preview-lane")
        .w(px(280.0))
        .flex_shrink_0()
        .p(px(14.0))
        .rounded(theme.radii.lg)
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.bg_card)
        .gap(px(12.0))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(theme.typography.sm)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .text_color(palette.text_secondary)
                        .child(t(locale, "pending.preview.title").to_string()),
                )
                .child(
                    Button::new("pending-preview-collapse")
                        .ghost()
                        .xsmall()
                        .compact()
                        .icon(Icon::new(YeziIcon::ChevronRight).size(px(13.0)))
                        .tooltip(t(locale, "pending.preview.collapse"))
                        .on_click(on_toggle_collapse),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(10.0))
                .child(icon)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(theme.typography.base)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .text_color(palette.text_primary)
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(name),
                        )
                        .child(
                            div()
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(id),
                        ),
                ),
        )
        .when(!item.description.trim().is_empty(), |this| {
            this.child(
                div()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_secondary)
                    .child(item.description.clone()),
            )
        })
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap(px(6.0))
                .child(StatusTag::new(cat_display).tone(NoticeTone::Info))
                .child(StatusTag::new(license_display)),
        )
        .child(
            v_flex()
                .w_full()
                .gap(px(4.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_secondary)
                        .child(t_args(
                            locale,
                            "pending.preview.platform_title",
                            &[("platform", platforms_display.as_str())],
                        )),
                )
                .child(
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_secondary)
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(t_args(
                            locale,
                            "pending.preview.homepage_title",
                            &[("homepage", homepage_display.as_str())],
                        )),
                ),
        )
        .into_any_element()
}
