//! 空状态原语（`EmptyState`、`FilterEmptyState`）。

use crate::assets::YeziIcon;
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, App, ClickEvent, ElementId,
    IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{v_flex, Icon};
use std::rc::Rc;

/// 标准空状态卡片（图标 + 标题 + 说明 + 可选主操作）。
#[derive(IntoElement)]
pub struct EmptyState {
    icon: Option<YeziIcon>,
    icon_color_warning: bool,
    title: Option<SharedString>,
    description: Option<SharedString>,
    action: Option<AnyElement>,
}

impl EmptyState {
    pub fn new() -> Self {
        Self {
            icon: None,
            icon_color_warning: false,
            title: None,
            description: None,
            action: None,
        }
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 错误/降级态时用警示色渲染图标以区分普通空态。
    pub fn warning_icon(mut self, warning: bool) -> Self {
        self.icon_color_warning = warning;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

impl Default for EmptyState {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let icon_color = if self.icon_color_warning {
            palette.status_warning
        } else {
            palette.text_tertiary
        };

        v_flex()
            .w_full()
            .items_center()
            .justify_center()
            .text_center()
            .px(px(24.0))
            .py(px(48.0))
            .bg(palette.bg_card)
            .border_1()
            .border_color(palette.border_default)
            .rounded(theme.radii.lg)
            .when_some(self.icon, |this, icon| {
                this.child(
                    div()
                        .mb(px(12.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(icon).size(px(40.0)).text_color(icon_color)),
                )
            })
            .when_some(self.title, |this, title| {
                this.child(
                    div()
                        .mb(px(8.0))
                        .text_size(theme.typography.lg)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .text_color(palette.text_primary)
                        .child(title),
                )
            })
            .when_some(self.description, |this, desc| {
                this.child(
                    div()
                        .max_w(px(440.0))
                        .text_size(theme.typography.base)
                        .line_height(relative(1.5))
                        .text_color(palette.text_secondary)
                        .child(desc),
                )
            })
            .when_some(self.action, |this, action| {
                this.child(div().mt(px(16.0)).child(action))
            })
    }
}

/// `FilterEmptyState` 重置按钮样式变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterEmptyVariant {
    #[default]
    Primary,
    Secondary,
}

type ResetCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 平台筛选或页内筛选结果为空时的统一空状态（内置重置筛选按钮）。
#[derive(IntoElement)]
pub struct FilterEmptyState {
    id: ElementId,
    icon: Option<YeziIcon>,
    title: SharedString,
    description: Option<SharedString>,
    reset_label: SharedString,
    variant: FilterEmptyVariant,
    on_reset: ResetCallback,
}

impl FilterEmptyState {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        reset_label: impl Into<SharedString>,
        on_reset: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            icon: None,
            title: title.into(),
            description: None,
            reset_label: reset_label.into(),
            variant: FilterEmptyVariant::Primary,
            on_reset: Rc::new(on_reset),
        }
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn variant(mut self, variant: FilterEmptyVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl RenderOnce for FilterEmptyState {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let on_reset = self.on_reset;
        let btn = Button::new(self.id)
            .label(self.reset_label)
            .on_click(move |ev, window, cx| {
                (on_reset)(ev, window, cx);
            });
        let btn = match self.variant {
            FilterEmptyVariant::Primary => btn.primary(),
            FilterEmptyVariant::Secondary => btn.secondary(),
        };

        let mut empty = EmptyState::new().title(self.title).action(btn);
        if let Some(icon) = self.icon {
            empty = empty.icon(icon);
        }
        if let Some(desc) = self.description {
            empty = empty.description(desc);
        }
        empty
    }
}
