//! 精选页冷启动兴趣选择器（`InterestPicker`）：10 个官方功能分类芯片多选并落库。

use crate::assets::YeziIcon;
use crate::components::InterestChips;
use crate::i18n::{t, Locale};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, App, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::BTreeSet;
use std::rc::Rc;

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
            .debug_selector(|| "interest-picker".into())
            .w_full()
            .px(px(20.0))
            .py(px(16.0))
            .gap(px(12.0))
            .rounded(theme.radii.xl)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_hero_banner)
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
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
                            .debug_selector(|| "interest-picker-skip".into())
                            .flex_shrink_0()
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
                InterestChips::new(self.selected, move |cat, window, cx| {
                    (on_toggle)(cat, window, cx);
                })
                .disabled(self.saving),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        Button::new("interest-picker-save")
                            .primary()
                            .h(theme.space(30.0))
                            .px(px(12.0))
                            .text_size(theme.typography.base)
                            .label(t(locale, "featured.interest.save").to_string())
                            .disabled(self.saving)
                            .on_click(move |_, window, cx| {
                                (on_save)(window, cx);
                            }),
                    )
                    .when(self.show_empty_error, |this| {
                        this.child(
                            div()
                                .text_size(theme.typography.sm)
                                .text_color(palette.status_danger)
                                .child(t(locale, "featured.interest.pick_one").to_string()),
                        )
                    }),
            )
    }
}
