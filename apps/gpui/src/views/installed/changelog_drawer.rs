//! 行下方展开的更新日志，版本差已写在行内。

use crate::components::MarkdownView;
use crate::i18n::{t, Locale};
use crate::theme::YeziTheme;
use crate::views::plugins::{TextCommands, TextSource};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::v_flex;
use yezi_core::models::UpdateItem;

/// 正文与插件结果在行内各自滚动的最大高度。
pub(super) const MAX_HEIGHT: f32 = 260.0;

pub(super) fn render_changelog_drawer(
    update: &UpdateItem,
    body: super::MarkdownDocument,
    locale: Locale,
    theme: &YeziTheme,
    commands: &Entity<TextCommands>,
    cx: &App,
) -> AnyElement {
    let palette = &theme.palette;
    let replaced = commands.read(cx).replaces();
    let scroll = commands.read(cx).scroll.clone();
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
        .when(!body.is_empty(), |this| {
            this.child(div().pb(px(10.0)).child(commands.clone()))
        })
        .when(body.is_empty(), |this| {
            this.child(
                div()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(t(locale, "installed.changelog_empty").to_string()),
            )
        })
        .when(!body.is_empty() && !replaced, |this| {
            this.child(
                div()
                    .id(SharedString::from(format!(
                        "changelog-scroll-{}",
                        update.app_id
                    )))
                    .w_full()
                    .max_h(px(MAX_HEIGHT))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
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

/// 插件命令针对的原文：这个应用、这个版本的更新日志。
pub(super) fn text_source(update: &UpdateItem, text: super::MarkdownDocument) -> TextSource {
    let target = update.release_target.as_ref();
    TextSource {
        app_id: update.app_id.clone(),
        kind: yezi_core::services::plugins::Kind::Changelog,
        language: String::new(),
        release_id: target.map(|r| r.id.clone()),
        tag: target.map(|r| r.tag.clone()),
        text,
    }
}
