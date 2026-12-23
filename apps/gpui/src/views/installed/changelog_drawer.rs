//! 行下方展开的更新日志，版本差已写在行内。

use crate::components::MarkdownView;
use crate::i18n::{t, Locale};
use crate::theme::YeziTheme;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::v_flex;
use yezi_core::models::UpdateItem;

pub fn render_changelog_drawer(
    update: &UpdateItem,
    body: super::MarkdownDocument,
    locale: Locale,
    theme: &YeziTheme,
) -> AnyElement {
    let palette = &theme.palette;
    v_flex()
        .id(SharedString::from(format!(
            "changelog-drawer-{}",
            update.app_id
        )))
        // 左缘与行内文字对齐：8px 内边距 + 36px 图标 + 10px 间距。
        .ml(px(54.0))
        .mr(px(8.0))
        .mt(px(2.0))
        .mb(px(8.0))
        .px(px(16.0))
        .py(px(12.0))
        .rounded(theme.radii.lg)
        .bg(palette.bg_card)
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
