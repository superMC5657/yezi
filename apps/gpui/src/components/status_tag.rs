//! 状态标签与认证/星标标记（`StatusTag`、`VerifiedBadge`、`StarTag`）。

use crate::assets::YeziIcon;
use crate::i18n::{t, Locale};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, App, ElementId, FontFeatures,
    InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, Icon};
use std::sync::Arc;

/// 文字型中性状态标记（已归档 / 本地收录 / 已提交 / 已锁定 / 置顶推荐），不承载数量。
#[derive(IntoElement)]
pub struct StatusTag {
    label: SharedString,
    tone: Option<NoticeTone>,
    brand_accent: bool,
    bordered: bool,
    icon: Option<YeziIcon>,
}

impl StatusTag {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            tone: None,
            brand_accent: false,
            bordered: false,
            icon: None,
        }
    }

    /// 可选语义着色（默认无边框浅填充，匹配 Tauri `.status-tag`）。
    pub fn tone(mut self, tone: NoticeTone) -> Self {
        self.tone = Some(tone);
        self
    }

    /// 品牌浅紫底 + 品牌紫字（无边框），匹配 Tauri `.app-tag-locked` / `.manage-version-chip.is-target` / 已提交标记。
    pub fn brand_accent(mut self) -> Self {
        self.brand_accent = true;
        self
    }

    /// 显式显示语义细描边。
    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    /// 可选前置图标（使用对应语义图标色或中性 `text_tertiary`）。
    pub fn icon(mut self, icon: YeziIcon) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl RenderOnce for StatusTag {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let (bg, border, text_color, icon_color) = if self.brand_accent {
            (
                palette.brand_subtle,
                if self.bordered {
                    palette.border_nav_active
                } else {
                    gpui::transparent_black()
                },
                palette.brand_primary,
                palette.brand_primary,
            )
        } else {
            match self.tone {
                Some(tone) => {
                    let colors = tone.colors(palette);
                    (
                        colors.background,
                        if self.bordered {
                            colors.border
                        } else {
                            gpui::transparent_black()
                        },
                        colors.text,
                        colors.icon,
                    )
                }
                None => (
                    palette.bg_fill_control,
                    if self.bordered {
                        palette.border_subtle
                    } else {
                        gpui::transparent_black()
                    },
                    palette.text_tertiary,
                    palette.text_tertiary,
                ),
            }
        };

        h_flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .h(theme.space(18.0))
            .px(px(4.0))
            .rounded(theme.radii.xs)
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(text_color)
            .text_size(theme.typography.xs)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .line_height(relative(1.0))
            .whitespace_nowrap()
            .when_some(self.icon, |el, icon| {
                el.child(
                    Icon::new(icon)
                        .size(theme.space(10.0))
                        .text_color(icon_color),
                )
            })
            .child(self.label)
    }
}

/// 认证徽标变体：官方验证蓝标优先，本地库行回退橘黄徽标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VerifiedBadgeVariant {
    Verified,
    Local,
}

/// 认证徽标尺寸档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VerifiedBadgeSize {
    #[default]
    Sm,
    Md,
}

impl VerifiedBadgeSize {
    pub const fn icon_px(self) -> f32 {
        match self {
            Self::Sm => 13.0,
            Self::Md => 18.0,
        }
    }
}

/// 判定状态是否属于本地库成员（`collected` / `local_collected` / `submitted`）。
pub fn is_local_library_status(status: Option<&str>) -> bool {
    crate::stores::selectors::is_local_library_status(status.map(str::trim))
}

/// 判定认证徽标变体：官方已验证优先返回 `Verified`，本地收录行返回 `Local`，其余 `None`。
pub fn resolve_verified_badge_variant(
    is_verified: bool,
    source: Option<&str>,
    status: Option<&str>,
) -> Option<VerifiedBadgeVariant> {
    if is_verified {
        Some(VerifiedBadgeVariant::Verified)
    } else if source.map(str::trim) == Some("local") || is_local_library_status(status) {
        Some(VerifiedBadgeVariant::Local)
    } else {
        None
    }
}

/// 官方认证 / 本地收录徽标。
#[derive(IntoElement)]
pub struct VerifiedBadge {
    id: Option<ElementId>,
    variant: VerifiedBadgeVariant,
    size: VerifiedBadgeSize,
    title: Option<SharedString>,
}

impl VerifiedBadge {
    pub fn new(variant: VerifiedBadgeVariant) -> Self {
        Self {
            id: None,
            variant,
            size: VerifiedBadgeSize::Sm,
            title: None,
        }
    }

    pub fn from_app(is_verified: bool, source: Option<&str>, status: Option<&str>) -> Option<Self> {
        resolve_verified_badge_variant(is_verified, source, status).map(Self::new)
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn size(mut self, size: VerifiedBadgeSize) -> Self {
        self.size = size;
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
}

impl RenderOnce for VerifiedBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = &YeziTheme::global(cx).palette;
        let locale = Locale::current(cx);
        let color = match self.variant {
            VerifiedBadgeVariant::Verified => palette.brand_primary,
            VerifiedBadgeVariant::Local => palette.status_warning,
        };
        let resolved_title: SharedString = self.title.unwrap_or_else(|| match self.variant {
            VerifiedBadgeVariant::Verified => t(locale, "app.verified_badge").into(),
            VerifiedBadgeVariant::Local => t(locale, "app.local_badge").into(),
        });

        let icon = Icon::new(YeziIcon::BadgeCheck)
            .size(YeziTheme::global(cx).space(self.size.icon_px()))
            .text_color(color);

        if let Some(id) = self.id {
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .tooltip(move |window, cx| Tooltip::new(resolved_title.clone()).build(window, cx))
                .child(icon)
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(icon)
                .into_any_element()
        }
    }
}

/// 紧凑格式化 GitHub Star 数（`>= 1000` 显示为 `1.2k`）。
pub fn format_stars(stars: u64) -> String {
    if stars >= 1000 {
        format!("{:.1}k", stars as f64 / 1000.0)
    } else {
        stars.to_string()
    }
}

/// 卡片底部星数标签：语义黄星标 + 紧凑缩写星数。
#[derive(IntoElement)]
pub struct StarTag {
    stars: u64,
}

impl StarTag {
    pub fn new(stars: u64) -> Self {
        Self { stars }
    }
}

impl RenderOnce for StarTag {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.0))
            .px(px(6.0))
            .py(px(2.0))
            .rounded(theme.radii.xs)
            .border_1()
            .border_color(gpui::transparent_black())
            .bg(palette.bg_fill_control)
            .text_color(palette.text_primary)
            .text_size(theme.typography.xs)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .font_features(FontFeatures(Arc::new(vec![("tnum".to_string(), 1)])))
            .line_height(relative(1.2))
            .whitespace_nowrap()
            .child(
                Icon::new(YeziIcon::StarFill)
                    .size(theme.space(11.0))
                    .text_color(palette.accent_star),
            )
            .child(format_stars(self.stars))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_verified_badge_variant_prioritizes_official_over_local() {
        assert_eq!(
            resolve_verified_badge_variant(true, Some("local"), Some("collected")),
            Some(VerifiedBadgeVariant::Verified)
        );
        assert_eq!(
            resolve_verified_badge_variant(false, Some("local"), None),
            Some(VerifiedBadgeVariant::Local)
        );
        assert_eq!(
            resolve_verified_badge_variant(false, None, Some("collected")),
            Some(VerifiedBadgeVariant::Local)
        );
        assert_eq!(
            resolve_verified_badge_variant(false, None, Some("local_collected")),
            Some(VerifiedBadgeVariant::Local)
        );
        assert_eq!(
            resolve_verified_badge_variant(false, None, Some("submitted")),
            Some(VerifiedBadgeVariant::Local)
        );
        assert_eq!(
            resolve_verified_badge_variant(false, Some("remote"), Some("draft")),
            None
        );
    }

    #[test]
    fn format_stars_formats_thousands_compactly() {
        assert_eq!(format_stars(0), "0");
        assert_eq!(format_stars(999), "999");
        assert_eq!(format_stars(1000), "1.0k");
        assert_eq!(format_stars(12_450), "12.4k");
    }
}
