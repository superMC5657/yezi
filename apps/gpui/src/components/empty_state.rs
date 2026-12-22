//! 空状态原语（`EmptyState`、`FilterEmptyState`）。

use crate::assets::YeziIcon;
use crate::components::status_icon;
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, App, ClickEvent, ElementId,
    IntoElement, ParentElement as _, Pixels, RenderOnce, SharedString, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::v_flex;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EmptyIconTone {
    #[default]
    Muted,
    Warning,
    Danger,
    Success,
}

/// 标准空状态卡片（图标 + 标题 + 说明 + 可选主操作）。
#[derive(IntoElement)]
pub struct EmptyState {
    icon: Option<YeziIcon>,
    icon_size: Pixels,
    icon_tone: EmptyIconTone,
    title: Option<SharedString>,
    description: Option<SharedString>,
    action: Option<AnyElement>,
}

impl EmptyState {
    pub fn new() -> Self {
        Self {
            icon: None,
            icon_size: px(40.0),
            icon_tone: EmptyIconTone::Muted,
            title: None,
            description: None,
            action: None,
        }
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn icon_size(mut self, size: Pixels) -> Self {
        self.icon_size = size;
        self
    }

    /// 错误/降级态时用警示色渲染图标以区分普通空态。
    pub fn warning_icon(mut self, warning: bool) -> Self {
        if warning {
            self.icon_tone = EmptyIconTone::Warning;
        }
        self
    }

    /// 网络/加载错误态用危险色渲染图标。
    pub fn danger_icon(mut self, danger: bool) -> Self {
        if danger {
            self.icon_tone = EmptyIconTone::Danger;
        }
        self
    }

    /// 成功/全最新空态用成功色渲染图标。
    pub fn success_icon(mut self, success: bool) -> Self {
        if success {
            self.icon_tone = EmptyIconTone::Success;
        }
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
        let icon_color = match self.icon_tone {
            EmptyIconTone::Muted => palette.text_tertiary,
            EmptyIconTone::Warning => palette.status_warning,
            EmptyIconTone::Danger => palette.status_danger,
            EmptyIconTone::Success => palette.status_success,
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
            .border_color(palette.border_subtle)
            .rounded(theme.radii.xl)
            .when_some(self.icon, |this, icon| {
                this.child(
                    div()
                        .mb(px(12.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(status_icon(icon, self.icon_size, Some(icon_color))),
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
    icon_size: Option<Pixels>,
    danger_icon: bool,
    title: SharedString,
    description: Option<SharedString>,
    reset_label: SharedString,
    variant: FilterEmptyVariant,
    compact_action: bool,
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
            icon_size: None,
            danger_icon: false,
            title: title.into(),
            description: None,
            reset_label: reset_label.into(),
            variant: FilterEmptyVariant::Primary,
            compact_action: false,
            on_reset: Rc::new(on_reset),
        }
    }

    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn icon_size(mut self, size: Pixels) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn danger_icon(mut self, danger: bool) -> Self {
        self.danger_icon = danger;
        self
    }

    pub fn compact_action(mut self, compact: bool) -> Self {
        self.compact_action = compact;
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
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let on_reset = self.on_reset;
        let btn = Button::new(self.id)
            .label(self.reset_label)
            .h(theme.space(if self.compact_action { 28.0 } else { 30.0 }))
            .px(px(if self.compact_action { 8.0 } else { 12.0 }))
            .text_size(if self.compact_action {
                theme.typography.sm
            } else {
                theme.typography.base
            })
            .on_click(move |ev, window, cx| {
                (on_reset)(ev, window, cx);
            });
        let btn = match self.variant {
            FilterEmptyVariant::Primary => btn.primary(),
            FilterEmptyVariant::Secondary => btn.secondary(),
        };

        let mut empty = EmptyState::new()
            .title(self.title)
            .danger_icon(self.danger_icon)
            .action(btn);
        if let Some(icon) = self.icon {
            empty = empty.icon(icon);
        }
        if let Some(sz) = self.icon_size {
            empty = empty.icon_size(sz);
        }
        if let Some(desc) = self.description {
            empty = empty.description(desc);
        }
        empty
    }
}
