//! 精选页冷启动兴趣选择器（`InterestPicker`）：10 个官方功能分类芯片多选并落库。

use crate::assets::YeziIcon;
use crate::i18n::{t, Locale};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::views::featured::reasons::category_name;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, App, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::BTreeSet;
use std::rc::Rc;
use yezi_core::db::custom_apps::OFFICIAL_CATEGORIES;

type ToggleCategoryFn = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type ActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// 冷启动兴趣选择卡：在 `ProfileState::Cold` 时占据 Hero 位置。
#[derive(IntoElement)]
pub struct InterestPicker {
    selected: BTreeSet<String>,
    show_empty_error: bool,
    saving: bool,
    on_toggle: ToggleCategoryFn,
    on_save: ActionFn,
    on_skip: ActionFn,
}

impl InterestPicker {
    pub fn new(
        selected: BTreeSet<String>,
        show_empty_error: bool,
        saving: bool,
        on_toggle: impl Fn(&str, &mut Window, &mut App) + 'static,
        on_save: impl Fn(&mut Window, &mut App) + 'static,
        on_skip: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            selected,
            show_empty_error,
            saving,
            on_toggle: Rc::new(on_toggle),
            on_save: Rc::new(on_save),
            on_skip: Rc::new(on_skip),
        }
    }
}

impl RenderOnce for InterestPicker {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let on_toggle = self.on_toggle;
        let on_save = self.on_save;
        let on_skip = self.on_skip;

        v_flex()
            .id("interest-picker")
            .w_full()
            .p(px(18.0))
            .gap(px(12.0))
            .rounded(theme.radii.xl)
            .border_1()
            .border_color(palette.border_default)
            .bg(palette.bg_card)
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.md)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child(t(locale, "featured.interest.title").to_string()),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_secondary)
                                    .text_size(theme.typography.sm)
                                    .line_height(relative(1.45))
                                    .child(t(locale, "featured.interest.desc").to_string()),
                            ),
                    )
                    .child(
                        Button::new("interest-picker-skip")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                            .tooltip(t(locale, "featured.interest.skip").to_string())
                            .on_click(move |_, window, cx| {
                                (on_skip)(window, cx);
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .children(OFFICIAL_CATEGORIES.iter().map(|cat| {
                        let cat_str = *cat;
                        let is_selected = self.selected.contains(cat_str);
                        let toggle_cb = Rc::clone(&on_toggle);
                        let (bg, border, fg) = if is_selected {
                            (
                                palette.brand_subtle,
                                palette.border_nav_active,
                                palette.brand_primary,
                            )
                        } else {
                            (
                                palette.bg_fill_control,
                                palette.border_subtle,
                                palette.text_secondary,
                            )
                        };
                        h_flex()
                            .id(SharedString::from(format!("interest-chip-{cat_str}")))
                            .h(px(28.0))
                            .px(px(10.0))
                            .gap(px(5.0))
                            .items_center()
                            .rounded(theme.radii.pill)
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .text_color(fg)
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.bg_fill_control_hover)
                                    .text_color(palette.text_primary)
                            })
                            .on_click(move |_, window, cx| {
                                (toggle_cb)(cat_str, window, cx);
                            })
                            .when(is_selected, |this| {
                                this.child(
                                    Icon::new(YeziIcon::Check)
                                        .size(px(12.0))
                                        .text_color(palette.brand_primary),
                                )
                            })
                            .child(div().child(category_name(locale, cat_str)))
                    })),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(10.0))
                    .pt(px(2.0))
                    .child(
                        Button::new("interest-picker-save")
                            .primary()
                            .small()
                            .label(t(locale, "featured.interest.save").to_string())
                            .disabled(self.saving)
                            .on_click(move |_, window, cx| {
                                (on_save)(window, cx);
                            }),
                    )
                    .when(self.show_empty_error, |this| {
                        this.child(
                            div()
                                .text_color(palette.status_danger)
                                .text_size(theme.typography.sm)
                                .child(t(locale, "featured.interest.pick_one").to_string()),
                        )
                    }),
            )
    }
}
