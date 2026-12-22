//! 更新日志展开抽屉（`ChangelogDrawer`）。

use crate::assets::YeziIcon;
use crate::components::panel_row::PanelRowCorners as _;
use crate::components::MarkdownView;
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, OpenModal};
use crate::theme::YeziTheme;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::{h_flex, v_flex, Icon};
use yezi_core::models::UpdateItem;

pub fn render_changelog_drawer(
    update: &UpdateItem,
    body: super::MarkdownDocument,
    is_last: bool,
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

    v_flex()
        .id(SharedString::from(format!(
            "changelog-drawer-{}",
            update.app_id
        )))
        .w_full()
        .gap(px(8.0))
        .pl(px(62.0))
        .pr(px(16.0))
        .py(px(12.0))
        .bg(palette.bg_canvas)
        .panel_row_corners(theme, false, is_last)
        .border_t_1()
        .border_color(palette.border_subtle)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_tertiary)
                        .child(header_title),
                )
                .child(
                    h_flex()
                        .id(SharedString::from(format!(
                            "changelog-detail-{}",
                            update.app_id
                        )))
                        .h(px(18.0))
                        .px(px(6.0))
                        .gap(px(4.0))
                        .items_center()
                        .rounded(theme.radii.xs)
                        .border_1()
                        .border_dashed()
                        .border_color(palette.border_default)
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_secondary)
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(palette.bg_hover)
                                .border_color(palette.border_highlight)
                                .text_color(palette.text_primary)
                        })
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
                        })
                        .child(Icon::new(YeziIcon::ExternalLink).size(px(11.0)))
                        .child(t(locale, "installed.open_app_detail").to_string()),
                ),
        )
        .when(body.is_empty(), |this| {
            this.child(
                div()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(t(locale, "installed.changelog_empty").to_string()),
            )
        })
        .when(!body.is_empty(), |this| {
            this.child(
                div()
                    .id(SharedString::from(format!(
                        "changelog-scroll-{}",
                        update.app_id
                    )))
                    .w_full()
                    .max_h(px(260.0))
                    .overflow_y_scroll()
                    .pr(px(4.0))
                    .child(
                        MarkdownView::new(
                            SharedString::from(format!("changelog-md-{}", update.app_id)),
                            body,
                        )
                        .scrollable(false),
                    ),
            )
        })
        .into_any_element()
}
