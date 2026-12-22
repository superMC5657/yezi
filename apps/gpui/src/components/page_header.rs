//! 视图顶部的页面大标题（对应 Tauri 端 `PageHeader`）。

use crate::assets::YeziIcon;
use crate::components::CountBadge;
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, App, IntoElement,
    ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
};
use gpui_component::{h_flex, Icon};

/// 左侧标题、数量角标与副标题，右侧动作区；自带与正文之间的 16px 间距。
#[derive(IntoElement)]
pub struct PageHeader {
    title: SharedString,
    icon: Option<YeziIcon>,
    count: Option<usize>,
    subtitle: Option<SharedString>,
    actions: Option<AnyElement>,
}

impl PageHeader {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            count: None,
            subtitle: None,
            actions: None,
        }
    }

    /// 仅子页（如某个分类）传入，用于标识当前对象；一级页面只放文字标题。
    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 标题角标；数据未就绪时传 `None`，不渲染。
    pub fn count(mut self, count: impl Into<Option<usize>>) -> Self {
        self.count = count.into();
        self
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 右侧动作区：按钮或页内搜索框。
    pub fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }
}

impl RenderOnce for PageHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        h_flex()
            .w_full()
            .min_h(theme.space(32.0))
            .mt(px(4.0))
            .mb(px(16.0))
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .when_some(self.icon, |row, icon| {
                                row.child(
                                    Icon::new(icon)
                                        .size(px(20.0))
                                        .flex_shrink_0()
                                        .text_color(palette.text_secondary),
                                )
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(theme.typography.xxl)
                                    .line_height(relative(1.3))
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(self.title),
                            )
                            .when_some(self.count, |row, count| row.child(CountBadge::new(count))),
                    )
                    .when_some(self.subtitle, |col, subtitle| {
                        col.child(
                            div()
                                .mt(px(4.0))
                                .text_size(theme.typography.sm)
                                .line_height(relative(1.5))
                                .text_color(palette.text_secondary)
                                .child(subtitle),
                        )
                    }),
            )
            .when_some(self.actions, |row, actions| {
                row.child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .child(actions),
                )
            })
    }
}
