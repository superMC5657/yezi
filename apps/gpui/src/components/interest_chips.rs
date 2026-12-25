//! 10 个官方功能分类的多选胶囊组（`InterestChips`），供精选页冷启动与设置页用户画像共用。

use crate::assets::YeziIcon;
use crate::components::{localized_category_label, RevealOnFocus as _};
use crate::i18n::Locale;
use crate::theme::{YeziTheme, FONT_WEIGHT_REGULAR};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window,
};
use gpui_component::{h_flex, Icon};
use std::collections::BTreeSet;
use std::rc::Rc;
use yezi_core::db::custom_apps::OFFICIAL_CATEGORIES;

type ToggleCategoryFn = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// 切换分类集合中的某一项，返回新的规范化集合。
pub fn toggle_category(prev: &BTreeSet<String>, category: &str) -> BTreeSet<String> {
    let mut next = prev.clone();
    let key = category.trim().to_lowercase();
    if key.is_empty() {
        return next;
    }
    if !next.remove(&key) {
        next.insert(key);
    }
    next
}

/// 按官方标准分类顺序导出已选分类 key。
pub fn ordered_categories(selected: &BTreeSet<String>) -> Vec<String> {
    OFFICIAL_CATEGORIES
        .iter()
        .filter(|&&cat| selected.contains(cat))
        .map(|&cat| cat.to_string())
        .collect()
}

/// 将任意来源的分类列表归一化为官方分类集合（去除空白、统一小写、过滤未知分类）。
pub fn normalize_interest_seeds(seeds: &[String]) -> BTreeSet<String> {
    seeds
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty() && OFFICIAL_CATEGORIES.contains(&s.as_str()))
        .collect()
}

/// 10 个标准分类的多选胶囊组，供精选页冷启动与用户画像设置页共用。
#[derive(IntoElement)]
pub struct InterestChips {
    selected: BTreeSet<String>,
    disabled: bool,
    id_prefix: SharedString,
    on_toggle: ToggleCategoryFn,
}

impl InterestChips {
    pub fn new(
        selected: BTreeSet<String>,
        on_toggle: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            selected,
            disabled: false,
            id_prefix: SharedString::from("interest-chip"),
            on_toggle: Rc::new(on_toggle),
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn id_prefix(mut self, prefix: impl Into<SharedString>) -> Self {
        self.id_prefix = prefix.into();
        self
    }
}

impl RenderOnce for InterestChips {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let on_toggle = self.on_toggle;
        let disabled = self.disabled;
        let id_prefix = self.id_prefix;

        div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .children(OFFICIAL_CATEGORIES.iter().map(|cat| {
                let cat_str = *cat;
                let is_selected = self.selected.contains(cat_str);
                let toggle_cb = Rc::clone(&on_toggle);
                let label = localized_category_label(cat_str, cat_str, locale);
                let (bg, border, fg) = if is_selected {
                    (
                        palette.brand_subtle,
                        palette.border_nav_active,
                        palette.color_nav_active,
                    )
                } else {
                    (
                        gpui::transparent_black(),
                        palette.border_default,
                        palette.text_secondary,
                    )
                };
                h_flex()
                    .id(SharedString::from(format!("{id_prefix}-{cat_str}")))
                    .debug_selector(|| format!("{id_prefix}-{cat_str}"))
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .aria_toggled(if is_selected {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .px(px(12.0))
                    .py(px(4.0))
                    .gap(px(4.0))
                    .items_center()
                    .rounded(theme.radii.pill)
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .text_color(fg)
                    .text_size(theme.typography.sm)
                    .font_weight(FONT_WEIGHT_REGULAR)
                    .when(disabled, |this| this.opacity(0.45).cursor_default())
                    .when(!disabled, |this| {
                        this.tab_index(0)
                            .focus_visible(|s| s.border_color(palette.focus_ring))
                            .cursor_pointer()
                            .hover(move |s| {
                                s.bg(if is_selected {
                                    palette.brand_subtle
                                } else {
                                    palette.bg_hover
                                })
                            })
                    })
                    .on_click(move |_, window, cx| {
                        if !disabled {
                            (toggle_cb)(cat_str, window, cx);
                        }
                    })
                    .when(is_selected, |this| {
                        this.child(
                            Icon::new(YeziIcon::Check)
                                .size(px(12.0))
                                .text_color(palette.color_nav_active),
                        )
                    })
                    .child(div().child(label))
                    .reveal_on_focus()
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_and_order_follow_official_categories() {
        let mut set = BTreeSet::new();
        set = toggle_category(&set, "games");
        set = toggle_category(&set, "media");
        set = toggle_category(&set, "dev");
        assert_eq!(ordered_categories(&set), vec!["media", "dev", "games"]);

        set = toggle_category(&set, "dev");
        assert_eq!(ordered_categories(&set), vec!["media", "games"]);
    }

    #[test]
    fn normalize_filters_unknown_and_normalizes_case() {
        let seeds = vec![
            " Dev ".to_string(),
            "".to_string(),
            "GAMES".to_string(),
            "not-a-category".to_string(),
        ];
        let norm = normalize_interest_seeds(&seeds);
        assert_eq!(ordered_categories(&norm), vec!["dev", "games"]);
    }

    #[gpui::test]
    fn chips_toggle_from_the_keyboard(cx: &mut gpui::TestAppContext) {
        use crate::components::app_card::press_card_key;
        use gpui::AppContext as _;
        use std::cell::RefCell;

        struct Chips(Rc<RefCell<Vec<String>>>);
        impl gpui::Render for Chips {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let toggled = Rc::clone(&self.0);
                InterestChips::new(BTreeSet::new(), move |cat, _, _| {
                    toggled.borrow_mut().push(cat.to_string());
                })
            }
        }

        let toggled = Rc::new(RefCell::new(Vec::new()));
        let view_toggled = Rc::clone(&toggled);
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            let view = cx.new(|_| Chips(view_toggled));
            gpui_component::Root::new(view, window, cx)
        });
        let mut vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        for key in ["tab", "space", "tab", "enter"] {
            press_card_key(&mut vcx, key);
        }
        assert_eq!(*toggled.borrow(), OFFICIAL_CATEGORIES[..2]);
    }
}
