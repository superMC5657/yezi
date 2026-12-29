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
    store: gpui::Entity<crate::stores::AppStore>,
    cx: &gpui::App,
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
        .when(
            !body.is_empty()
                && crate::modals::plugins::has_commands(
                    yezi_core::services::plugins::Kind::Changelog,
                    cx,
                ),
            |this| {
                let reference = super::changelog_drawer::reference(update);
                this.child(
                    crate::components::ActionButton::new(
                        SharedString::from(format!("changelog-plugins-{}", update.app_id)),
                        t(locale, "plugins.title"),
                    )
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        store.update(cx, |s, cx| {
                            s.open_modal(
                                crate::stores::OpenModal::Plugins(Some(reference.clone())),
                                cx,
                            )
                        });
                    }),
                )
            },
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

fn reference(update: &UpdateItem) -> yezi_core::services::plugins::Reference {
    let target = update.release_target.as_ref();
    yezi_core::services::plugins::Reference {
        app_id: update.app_id.clone(),
        kind: yezi_core::services::plugins::Kind::Changelog,
        language: String::new(),
        digest: yezi_core::sha256_digest_hex(update.changelog.as_bytes()),
        release_id: target.map(|r| r.id.clone()),
        tag: target.map(|r| r.tag.clone()),
    }
}
