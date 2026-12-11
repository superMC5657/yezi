//! 设置页「用户画像」中的感兴趣方向状态与行内多选编辑器组件（`AffinityInterestsRow`）。

use crate::assets::YeziIcon;
use crate::components::{
    normalize_interest_seeds, ordered_categories, toggle_category, InterestChips,
};
use crate::i18n::{t, Locale};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::BTreeSet;
use std::rc::Rc;

type ActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
type ToggleCallback = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// 设置页「感兴趣的方向」的编辑状态与草稿集合。
#[derive(Default)]
pub(crate) struct AffinityInterestsState {
    pub(crate) saving: bool,
    pub(crate) editing: bool,
    pub(crate) draft: BTreeSet<String>,
}

impl AffinityInterestsState {
    pub(crate) fn current_ordered(seeds: &[String]) -> Vec<String> {
        ordered_categories(&normalize_interest_seeds(seeds))
    }

    pub(crate) fn draft_ordered(&self) -> Vec<String> {
        ordered_categories(&self.draft)
    }

    pub(crate) fn is_dirty(&self, seeds: &[String]) -> bool {
        Self::current_ordered(seeds) != self.draft_ordered()
    }

    pub(crate) fn open(&mut self, seeds: &[String]) {
        self.draft = Self::current_ordered(seeds).into_iter().collect();
        self.editing = true;
    }

    pub(crate) fn cancel(&mut self) {
        self.editing = false;
    }

    pub(crate) fn toggle(&mut self, cat: &str) {
        self.draft = toggle_category(&self.draft, cat);
    }
}

/// 感兴趣方向设置行：未展开时提供清空/重选按钮，展开后展示 `InterestChips` 与保存/取消操作。
#[derive(IntoElement)]
pub(crate) struct AffinityInterestsRow {
    has_interests: bool,
    editing: bool,
    busy: bool,
    dirty: bool,
    draft: BTreeSet<String>,
    on_open: ActionCallback,
    on_clear: ActionCallback,
    on_toggle: ToggleCallback,
    on_save: ActionCallback,
    on_cancel: ActionCallback,
}

impl AffinityInterestsRow {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        has_interests: bool,
        editing: bool,
        busy: bool,
        dirty: bool,
        draft: BTreeSet<String>,
        on_open: impl Fn(&mut Window, &mut App) + 'static,
        on_clear: impl Fn(&mut Window, &mut App) + 'static,
        on_toggle: impl Fn(&str, &mut Window, &mut App) + 'static,
        on_save: impl Fn(&mut Window, &mut App) + 'static,
        on_cancel: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            has_interests,
            editing,
            busy,
            dirty,
            draft,
            on_open: Rc::new(on_open),
            on_clear: Rc::new(on_clear),
            on_toggle: Rc::new(on_toggle),
            on_save: Rc::new(on_save),
            on_cancel: Rc::new(on_cancel),
        }
    }
}

impl RenderOnce for AffinityInterestsRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let on_open = self.on_open;
        let on_clear = self.on_clear;
        let on_toggle = self.on_toggle;
        let on_save = self.on_save;
        let on_cancel = self.on_cancel;
        let busy = self.busy;
        let has_interests = self.has_interests;

        v_flex()
            .id("affinity-interests-row")
            .w_full()
            .pt(px(10.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .gap(px(10.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::Compass)
                                    .size(px(14.0))
                                    .text_color(palette.text_secondary),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child(
                                        t(locale, "affinity_privacy.interests_title").to_string(),
                                    ),
                            ),
                    )
                    .when(!self.editing, |this| {
                        this.child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .when(has_interests, |row| {
                                    let on_clear = Rc::clone(&on_clear);
                                    row.child(
                                        Button::new("affinity-clear-interests-btn")
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .disabled(busy)
                                            .label(
                                                t(locale, "affinity_privacy.clear_interests_btn")
                                                    .to_string(),
                                            )
                                            .on_click(move |_, window, cx| {
                                                on_clear(window, cx);
                                            }),
                                    )
                                })
                                .child(
                                    Button::new("affinity-edit-interests-btn")
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .disabled(busy)
                                        .label(
                                            if has_interests {
                                                t(locale, "affinity_privacy.reselect_interests_btn")
                                            } else {
                                                t(locale, "affinity_privacy.select_interests_btn")
                                            }
                                            .to_string(),
                                        )
                                        .on_click(move |_, window, cx| {
                                            on_open(window, cx);
                                        }),
                                ),
                        )
                    }),
            )
            .when(self.editing, |this| {
                this.child(
                    v_flex()
                        .id("affinity-interests-editor")
                        .w_full()
                        .gap(px(10.0))
                        .child(
                            InterestChips::new(self.draft, move |cat, window, cx| {
                                on_toggle(cat, window, cx);
                            })
                            .disabled(busy)
                            .id_prefix("affinity-interest-chip"),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Button::new("affinity-save-interests-btn")
                                        .primary()
                                        .xsmall()
                                        .compact()
                                        .disabled(busy || !self.dirty)
                                        .label(t(locale, "common.save").to_string())
                                        .on_click(move |_, window, cx| {
                                            on_save(window, cx);
                                        }),
                                )
                                .child(
                                    Button::new("affinity-cancel-interests-btn")
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .disabled(busy)
                                        .label(t(locale, "common.cancel").to_string())
                                        .on_click(move |_, window, cx| {
                                            on_cancel(window, cx);
                                        }),
                                ),
                        ),
                )
            })
    }
}
