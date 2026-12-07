//! 精选页「继续查看」最近浏览横向卡片条（`RecentStrip`）。

use crate::assets::YeziIcon;
use crate::components::{AppIconFrame, AppIconFrameSize, VerifiedBadge, VerifiedBadgeSize};
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, OpenModal};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::path::PathBuf;
use yezi_core::models::AppSummary;

/// 最近浏览区域最多展示的卡片数。
pub const RECENT_SECTION_MAX: usize = 8;

#[derive(IntoElement)]
pub struct RecentStrip {
    apps: Vec<AppSummary>,
    app_store: Entity<AppStore>,
}

impl RecentStrip {
    pub fn new(apps: Vec<AppSummary>, app_store: Entity<AppStore>) -> Self {
        Self { apps, app_store }
    }
}

impl RenderOnce for RecentStrip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.apps.is_empty() {
            return div().into_any_element();
        }
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let store_clear = self.app_store.clone();
        let store_item = self.app_store;
        let clear_label: SharedString = t(locale, "featured.clear_recent").into();

        v_flex()
            .id("featured-recent")
            .w_full()
            .gap(px(10.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Icon::new(YeziIcon::Eye)
                                    .size(px(15.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.md)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child(t(locale, "featured.recent").to_string()),
                            ),
                    )
                    .child(
                        Button::new("featured-clear-recent")
                            .secondary()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::Trash2).size(px(12.0)))
                            .label(clear_label.clone())
                            .tooltip(clear_label)
                            .on_click(move |_, _, cx| {
                                store_clear.update(cx, |s, cx| {
                                    s.mask_recent_views(cx);
                                });
                            }),
                    ),
            )
            .child(
                h_flex()
                    .id("featured-recent-strip")
                    .w_full()
                    .overflow_x_scroll()
                    .gap(px(10.0))
                    .pb(px(4.0))
                    .children(self.apps.into_iter().take(RECENT_SECTION_MAX).map(|app| {
                        let app_id = app.core.id.clone();
                        let name: SharedString = app.core.name.clone().into();
                        let badge = VerifiedBadge::from_app(
                            app.core.is_verified,
                            app.core.source.as_deref(),
                            app.core.status.as_deref(),
                        )
                        .map(|b| b.size(VerifiedBadgeSize::Sm));

                        let mut icon = AppIconFrame::new(app.core.name.clone())
                            .app_id(app_id.clone())
                            .size(AppIconFrameSize::Md);
                        let icon_str = app.core.icon.trim();
                        if !icon_str.is_empty() {
                            if icon_str.starts_with("http://") || icon_str.starts_with("https://") {
                                icon = icon.remote_url_hint(icon_str.to_string());
                            } else {
                                icon = icon.local_path(Some(PathBuf::from(icon_str)));
                            }
                        }

                        let store_click = store_item.clone();
                        let tip_name = name.clone();
                        h_flex()
                            .id(SharedString::from(format!("featured-recent-item-{app_id}")))
                            .flex_shrink_0()
                            .max_w(px(180.0))
                            .px(px(10.0))
                            .py(px(8.0))
                            .gap(px(8.0))
                            .items_center()
                            .rounded(theme.radii.md)
                            .border_1()
                            .border_color(palette.border_default)
                            .bg(palette.bg_card)
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.bg_hover)
                                    .border_color(palette.border_highlight)
                            })
                            .tooltip(move |window, cx| {
                                Tooltip::new(tip_name.clone()).build(window, cx)
                            })
                            .on_click(move |_, _, cx| {
                                store_click.update(cx, |s, cx| {
                                    s.open_modal(
                                        OpenModal::AppDetail {
                                            app_id: app_id.clone(),
                                            force_refresh: false,
                                        },
                                        cx,
                                    );
                                });
                            })
                            .child(icon)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .child(name),
                            )
                            .when_some(badge, |this, b| this.child(b))
                    })),
            )
            .into_any_element()
    }
}
