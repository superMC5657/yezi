//! 精选页「继续查看」最近浏览横向卡片条（`RecentStrip`）。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{AppIconFrame, AppIconFrameSize, FocusScroll, RevealOnFocus as _};
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, OpenModal};
use crate::theme::{YeziTheme, FONT_WEIGHT_REGULAR, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use yezi_core::config::get_project_config;
use yezi_core::models::AppSummary;

/// 最近浏览区域最多展示的应用数，取自 `config/yezi.toml` 的 `limits.recent_view_display_limit`。
pub fn recent_view_display_limit() -> usize {
    get_project_config().limits.recent_view_display_limit
}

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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.apps.is_empty() {
            return div().into_any_element();
        }
        let scroll = window
            .use_keyed_state("featured-recent-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let store_clear = self.app_store.clone();
        let store_item = self.app_store;
        let clear_label: SharedString = t(locale, "featured.clear_recent").into();

        v_flex()
            .id("featured-recent")
            .w_full()
            .mt(px(24.0))
            .child(
                h_flex()
                    .w_full()
                    .mb(px(8.0))
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Icon::new(YeziIcon::Eye)
                                    .size(px(16.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.base)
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
                    .track_scroll(&scroll)
                    .map(|area| FocusScroll::new(&scroll).horizontal(area, theme.space(24.0)))
                    .gap(px(4.0))
                    .p(px(2.0))
                    .children(self.apps.into_iter().map(|app| {
                        let app_id = app.core.id.clone();
                        let name: SharedString = app.core.name.clone().into();

                        let mut icon = AppIconFrame::new(app.core.name.clone())
                            .app_id(app_id.clone())
                            .size(AppIconFrameSize::Md);
                        icon = icon.icon_source(&app.core.icon);

                        let store_click = store_item.clone();
                        let tip_name = name.clone();
                        v_flex()
                            .id(SharedString::from(format!("featured-recent-item-{app_id}")))
                            .debug_selector(|| format!("featured-recent-item-{}", app_id))
                            .card_focus(palette.focus_ring, name.clone())
                            .flex_1()
                            .min_w(px(64.0))
                            .max_w(px(104.0))
                            .px(px(4.0))
                            .py(px(8.0))
                            .gap(px(6.0))
                            .items_center()
                            .rounded(theme.radii.lg)
                            .bg(gpui::transparent_black())
                            .cursor_pointer()
                            .hover(|s| s.bg(palette.bg_hover))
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
                                    .w_full()
                                    .min_w_0()
                                    .truncate()
                                    .text_center()
                                    .text_color(palette.text_secondary)
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_REGULAR)
                                    .child(name),
                            )
                            .reveal_on_focus()
                    })),
            )
            .into_any_element()
    }
}
