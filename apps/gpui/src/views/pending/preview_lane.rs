//! 收录实时预览栏（`PendingPreviewLane`，草稿表单上方通栏可折叠预览卡）。

use crate::assets::YeziIcon;
use crate::components::{AppIconFrame, AppIconFrameSize};
use crate::i18n::{t, Locale};
use crate::stores::is_remote_http_url;
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, ClickEvent, InteractiveElement as _,
    IntoElement, ParentElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use yezi_core::github::models::CatalogItem;

fn format_homepage_short(url: &str) -> String {
    let trimmed = url.trim();
    trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed)
        .trim_end_matches('/')
        .to_string()
}

pub fn render_pending_preview_lane(
    item: &CatalogItem,
    collapsed: bool,
    locale: Locale,
    theme: &YeziTheme,
    on_toggle_collapse: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let palette = &theme.palette;

    let resolved_id = if item.id.trim().is_empty() {
        t(locale, "pending.preview.empty_id").to_string()
    } else {
        item.id.clone()
    };

    let header = h_flex()
        .w_full()
        .h(px(36.0))
        .px(px(12.0))
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .when(!collapsed, |s| {
            s.border_b_1().border_color(palette.border_subtle)
        })
        .child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap(px(6.0))
                .child(
                    Icon::new(YeziIcon::Eye)
                        .size(px(13.0))
                        .text_color(palette.text_secondary),
                )
                .child(
                    div()
                        .text_size(theme.typography.xs)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child(t(locale, "pending.preview.title").to_string()),
                )
                .when(collapsed, |this| {
                    this.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(theme.radii.xs)
                            .bg(palette.bg_input)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .font_family(theme.mono_font_family.clone())
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_secondary)
                            .truncate()
                            .child(resolved_id.clone()),
                    )
                }),
        )
        .child(
            Button::new(if collapsed {
                "pending-preview-expand"
            } else {
                "pending-preview-collapse"
            })
            .ghost()
            .xsmall()
            .compact()
            .icon(
                Icon::new(if collapsed {
                    YeziIcon::ChevronDown
                } else {
                    YeziIcon::ChevronUp
                })
                .size(px(12.0)),
            )
            .label(if collapsed {
                t(locale, "pending.preview.expand")
            } else {
                t(locale, "pending.preview.collapse")
            })
            .on_click(on_toggle_collapse),
        );

    let mut card = v_flex()
        .id(if collapsed {
            "pending-preview-lane-collapsed"
        } else {
            "pending-preview-lane"
        })
        .w_full()
        .mb(px(12.0))
        .rounded(theme.radii.xl)
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.bg_card)
        .overflow_hidden()
        .child(header);

    if collapsed {
        return card.into_any_element();
    }

    let name = if item.name.trim().is_empty() {
        t(locale, "pending.preview.empty_name").to_string()
    } else {
        item.name.clone()
    };
    let cat_empty = item.category_name.trim().is_empty() && item.category.trim().is_empty();
    let cat_display = if !item.category_name.trim().is_empty() {
        item.category_name.clone()
    } else if !item.category.trim().is_empty() {
        item.category.clone()
    } else {
        t(locale, "pending.preview.empty_category").to_string()
    };
    let license_empty = item.license.trim().is_empty();
    let license_display = if license_empty {
        t(locale, "pending.preview.empty_license").to_string()
    } else {
        item.license.clone()
    };
    let homepage_raw = item
        .homepage
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let homepage_empty = homepage_raw.is_none();
    let homepage_display = homepage_raw
        .map(format_homepage_short)
        .unwrap_or_else(|| t(locale, "pending.preview.empty_homepage").to_string());

    let owner_repo = if !item.owner.trim().is_empty() || !item.repo.trim().is_empty() {
        format!("{} / {}", item.owner.trim(), item.repo.trim())
    } else {
        t(locale, "pending.preview.empty_repo").to_string()
    };
    let version = item.default_version.trim();

    let raw_desc = if locale == Locale::EnUs {
        item.description_en
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(item.description.trim())
    } else {
        item.description.trim()
    };
    let has_desc = !raw_desc.is_empty();
    let desc_text = if has_desc {
        raw_desc.to_string()
    } else {
        t(locale, "trends.no_desc").to_string()
    };

    let mut icon = AppIconFrame::new(item.name.clone()).size(AppIconFrameSize::Md);
    if is_remote_http_url(&item.icon) {
        icon = icon.remote_url_hint(item.icon.clone());
    }

    let pill = |is_empty: bool| {
        h_flex()
            .h(px(22.0))
            .px(px(8.0))
            .gap(px(4.0))
            .items_center()
            .rounded(theme.radii.xs)
            .bg(palette.bg_fill_control)
            .text_size(theme.typography.xs)
            .when(is_empty, |s| {
                s.border_1()
                    .border_dashed()
                    .border_color(palette.border_subtle)
                    .text_color(palette.text_tertiary)
                    .italic()
            })
            .when(!is_empty, |s| s.text_color(palette.text_secondary))
    };

    let mut plat_icons: Vec<YeziIcon> = Vec::new();
    for raw in &item.platforms {
        let ic = YeziIcon::for_platform(raw);
        if !plat_icons.contains(&ic) {
            plat_icons.push(ic);
        }
    }

    let body = v_flex()
        .w_full()
        .p(px(12.0))
        .gap(px(8.0))
        .bg(palette.bg_canvas)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(8.0))
                .child(icon)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(theme.typography.base)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(name),
                                )
                                .child(
                                    h_flex()
                                        .flex_shrink_0()
                                        .h(px(17.0))
                                        .px(px(4.0))
                                        .items_center()
                                        .rounded(theme.radii.xs)
                                        .bg(palette.bg_card)
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .font_family(theme.mono_font_family.clone())
                                        .text_size(px(10.0))
                                        .text_color(palette.text_tertiary)
                                        .child(resolved_id),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .child(div().truncate().child(owner_repo))
                                .when(!cat_empty, |this| {
                                    this.child("·")
                                        .child(div().flex_shrink_0().child(cat_display.clone()))
                                })
                                .when(!version.is_empty(), |this| {
                                    this.child("·")
                                        .child(div().flex_shrink_0().child(version.to_string()))
                                }),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .text_size(theme.typography.xs)
                .line_clamp(2)
                .text_ellipsis()
                .when(has_desc, |s| s.text_color(palette.text_secondary))
                .when(!has_desc, |s| s.text_color(palette.text_tertiary).italic())
                .child(desc_text),
        )
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap(px(6.0))
                .child(
                    pill(cat_empty)
                        .child(Icon::new(YeziIcon::Tag).size(px(10.0)))
                        .child(cat_display),
                )
                .child(
                    pill(license_empty)
                        .child(Icon::new(YeziIcon::ShieldCheck).size(px(11.0)))
                        .child(license_display),
                )
                .child(if plat_icons.is_empty() {
                    pill(true).child(t(locale, "pending.preview.empty_platforms").to_string())
                } else {
                    pill(false).children(
                        plat_icons
                            .into_iter()
                            .map(|ic| Icon::new(ic).size(px(11.0))),
                    )
                })
                .child(
                    pill(homepage_empty)
                        .child(Icon::new(YeziIcon::Globe).size(px(11.0)))
                        .child(div().max_w(px(220.0)).truncate().child(homepage_display)),
                ),
        );

    card = card.child(body);
    card.into_any_element()
}
