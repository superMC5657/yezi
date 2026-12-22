//! 流式更新检查进度横幅（`CheckProgressBanner`）。

use crate::assets::YeziIcon;
use crate::components::status_icon;
use crate::i18n::{t, t_args, Locale};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, InteractiveElement as _,
    IntoElement, ParentElement as _, Styled as _,
};
use gpui_component::h_flex;
use yezi_core::events::UpdateCheckProgress;

/// 渲染流式检查更新横幅（含已检查数 / 总数、当前正在检查的应用名与百分比进度条）。
pub fn render_check_progress_banner(
    progress: Option<&UpdateCheckProgress>,
    locale: Locale,
    theme: &YeziTheme,
) -> AnyElement {
    let palette = &theme.palette;
    let total = progress.map(|p| p.total).unwrap_or(0);
    let checked = progress.map(|p| p.checked).unwrap_or(0);
    let has_total = total > 0;
    let pct = if has_total {
        ((checked.saturating_mul(100)) / total).min(100) as f32
    } else {
        0.0
    };

    let current_suffix = progress
        .map(|p| p.app_name.trim())
        .filter(|name| !name.is_empty())
        .map(|name| t_args(locale, "installed.progress_comparing", &[("name", name)]))
        .unwrap_or_default();

    let checked_str = checked.to_string();
    let total_str = total.to_string();
    let detail_text = if has_total {
        t_args(
            locale,
            "installed.progress_checked",
            &[
                ("checked", &checked_str),
                ("total", &total_str),
                ("current", &current_suffix),
            ],
        )
    } else {
        String::new()
    };

    div()
        .id("installed-check-progress-banner")
        .relative()
        .w_full()
        .overflow_hidden()
        .rounded(theme.radii.xl)
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.bg_card)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .px(px(12.0))
                .py(px(8.0))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.0))
                        .child(status_icon(
                            YeziIcon::LoaderCircle,
                            px(12.0),
                            Some(palette.brand_primary),
                        ))
                        .child(
                            div()
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(t(locale, "installed.progress_title").to_string()),
                        )
                        .when(!detail_text.is_empty(), |this| {
                            this.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_secondary)
                                    .child(detail_text),
                            )
                        }),
                )
                .when(has_total, |this| {
                    this.child(
                        div()
                            .flex_shrink_0()
                            .font_family(theme.mono_font_family.clone())
                            .font_features(crate::components::count_badge::tabular_nums())
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_secondary)
                            .child(format!("{}%", pct.round() as u32)),
                    )
                }),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(2.0))
                .bg(palette.border_subtle)
                .child(
                    div()
                        .h_full()
                        .w(relative(pct / 100.0))
                        .bg(palette.brand_primary),
                ),
        )
        .into_any_element()
}
