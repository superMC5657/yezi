//! 更新日志展开抽屉（`ChangelogDrawer`）。

use crate::assets::YeziIcon;
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, OpenModal};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use yezi_core::models::UpdateItem;

pub fn render_changelog_drawer(
    update: &UpdateItem,
    app_store: Entity<AppStore>,
    locale: Locale,
    theme: &YeziTheme,
) -> AnyElement {
    let palette = &theme.palette;
    let app_id = update.app_id.clone();
    let header_title = t_args(
        locale,
        "installed.changelog_header",
        &[
            ("current", update.current_version.as_str()),
            ("latest", update.latest_version.as_str()),
        ],
    );
    let body = update.changelog.trim();
    let lines: Vec<String> = if body.is_empty() {
        Vec::new()
    } else {
        body.lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .take(40)
            .map(str::to_string)
            .collect()
    };

    v_flex()
        .id(SharedString::from(format!("changelog-drawer-{}", update.app_id)))
        .w_full()
        .gap(px(8.0))
        .px(px(16.0))
        .py(px(12.0))
        .bg(palette.card_bg_subtle)
        .border_b_1()
        .border_color(palette.border_subtle)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(theme.typography.sm)
                        .font_weight(FONT_WEIGHT_MEDIUM)
                        .text_color(palette.text_secondary)
                        .child(header_title),
                )
                .child(
                    Button::new(SharedString::from(format!("changelog-detail-{}", update.app_id)))
                        .ghost()
                        .xsmall()
                        .compact()
                        .icon(Icon::new(YeziIcon::ExternalLink).size(px(11.0)))
                        .label(t(locale, "installed.open_app_detail"))
                        .on_click(move |_, _, cx| {
                            app_store.update(cx, |s, cx| {
                                s.open_modal(
                                    OpenModal::AppDetail {
                                        app_id: app_id.clone(),
                                        force_refresh: false,
                                    },
                                    cx,
                                );
                            });
                        }),
                ),
        )
        .when(lines.is_empty(), |this| {
            this.child(
                div()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(t(locale, "installed.changelog_empty").to_string()),
            )
        })
        .when(!lines.is_empty(), |this| {
            this.child(
                v_flex()
                    .w_full()
                    .gap(px(4.0))
                    .max_h(px(220.0))
                    .children(lines.into_iter().map(|line| {
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .line_height(relative(1.45))
                            .child(line)
                    })),
            )
        })
        .into_any_element()
}
