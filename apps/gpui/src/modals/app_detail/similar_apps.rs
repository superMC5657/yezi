//! `AppDetailModal` 底部零网络「相似开源项目」栏（ADR-0030）：可解释理由徽章 + 原地切换对比。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{
    format_stars, localized_category_label, AppIconFrame, AppIconFrameSize, CountBadge,
    RevealOnFocus as _,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::AppDetailModal;
use crate::stores::{AppStore, PlatformId};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::platform_icon;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon};
use yezi_core::recommend::Reason;
use yezi_core::services::SimilarAppItem;

pub fn pick_similar_reason_label(reasons: &[Reason], locale: Locale) -> Option<String> {
    if let Some(Reason::Owner { owner }) =
        reasons.iter().find(|r| matches!(r, Reason::Owner { .. }))
    {
        return Some(t_args(
            locale,
            "detail.similar.reason_owner",
            &[("owner", owner.as_str())],
        ));
    }
    if let Some(Reason::Keywords { tokens }) = reasons
        .iter()
        .find(|r| matches!(r, Reason::Keywords { .. }))
    {
        if !tokens.is_empty() {
            let joined = tokens
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join(" / ");
            return Some(t_args(
                locale,
                "detail.similar.reason_keywords",
                &[("tokens", joined.as_str())],
            ));
        }
    }
    if let Some(Reason::Category { category }) = reasons
        .iter()
        .find(|r| matches!(r, Reason::Category { .. }))
    {
        if !category.trim().is_empty() {
            let cat_label = localized_category_label(category, category, locale);
            return Some(t_args(
                locale,
                "detail.similar.reason_category",
                &[("category", cat_label.as_str())],
            ));
        }
    }
    None
}

pub fn render_similar_apps(
    items: &[SimilarAppItem],
    app_store: &Entity<AppStore>,
    content_width: Pixels,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    if items.is_empty() {
        return div().into_any_element();
    }

    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let icon_store = app_store.read(cx).icon_store();
    // 以弹窗实际正文宽度为准，优先让星标、平台标识和长标题能同时读到。
    let gap = px(8.0);
    let min_card = theme.control(144.0);
    let columns = [4, 2, 1]
        .into_iter()
        .find(|&count| content_width >= min_card * count as f32 + gap * (count - 1) as f32)
        .unwrap_or(1);

    let cards: Vec<AnyElement> = items
        .iter()
        .enumerate()
        .map(|(ix, entry)| {
            let app = &entry.app.core;
            let app_id = app.id.clone();
            let reason_label = pick_similar_reason_label(&entry.reasons, locale);

            let mut frame = AppIconFrame::new(app.name.clone())
                .id(("detail-similar-icon", ix))
                .app_id(app.id.clone())
                .size(AppIconFrameSize::Sm);
            if let Some(store) = &icon_store {
                frame = frame.icon_store(store.clone());
            }
            let raw_icon = app.icon.trim();
            frame = frame.icon_source(raw_icon);

            let plat_icons: Vec<AnyElement> = app
                .platforms
                .iter()
                .take(4)
                .filter_map(|p| PlatformId::parse(p))
                .map(|pid| {
                    Icon::new(platform_icon(pid))
                        .size(px(11.0))
                        .text_color(palette.text_tertiary)
                        .into_any_element()
                })
                .collect();

            v_flex()
                .id(("detail-similar-card", ix))
                .debug_selector(|| format!("detail-similar-card-{ix}"))
                .card_focus(palette.focus_ring, app.name.clone())
                .when_some(reason_label.as_ref(), |card, reason| {
                    card.aria_description(reason.clone())
                })
                .flex_1()
                .min_w_0()
                .p(px(12.0))
                .gap(px(8.0))
                .rounded(theme.radii.lg)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.bg_card)
                .cursor_pointer()
                .hover(|s| {
                    s.bg(palette.bg_hover)
                        .border_color(palette.border_highlight)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.switch_app(app_id.clone(), false, window, cx);
                }))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(8.0))
                        .child(frame)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(palette.text_primary)
                                        .text_size(theme.typography.sm)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .child(app.name.clone()),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .font_features(
                                                    crate::components::count_badge::tabular_nums(),
                                                )
                                                .child(
                                                    Icon::new(YeziIcon::StarFill)
                                                        .size(px(10.0))
                                                        .text_color(palette.accent_star),
                                                )
                                                .child(format_stars(app.stars)),
                                        )
                                        .when(!plat_icons.is_empty(), |row| {
                                            row.child(
                                                h_flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .children(plat_icons),
                                            )
                                        }),
                                ),
                        ),
                )
                .when_some(reason_label, |col, reason| {
                    let tooltip = reason.clone();
                    col.child(
                        div()
                            .id(("detail-similar-reason", ix))
                            .min_w_0()
                            .max_w_full()
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(theme.radii.xs)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .bg(palette.bg_fill_control)
                            .text_color(palette.text_tertiary)
                            .text_size(theme.typography.xs)
                            .truncate()
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip.clone()).build(window, cx)
                            })
                            .child(reason),
                    )
                })
                .reveal_on_focus()
                .into_any_element()
        })
        .collect();

    let mut rows: Vec<AnyElement> = Vec::new();
    let mut iter = cards.into_iter();
    loop {
        let chunk: Vec<AnyElement> = iter.by_ref().take(columns).collect();
        if chunk.is_empty() {
            break;
        }
        let missing = columns - chunk.len();
        let mut row = h_flex().w_full().gap(gap).children(chunk);
        for _ in 0..missing {
            row = row.child(div().flex_1().min_w_0());
        }
        rows.push(row.into_any_element());
    }

    v_flex()
        .w_full()
        .mt(px(4.0))
        .pt(px(16.0))
        .gap(px(8.0))
        .border_t_1()
        .border_color(palette.border_subtle)
        .child(
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.md)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(t(locale, "detail.similar.title")),
                )
                .child(CountBadge::new(items.len())),
        )
        .child(v_flex().w_full().gap(px(8.0)).children(rows))
        .into_any_element()
}
