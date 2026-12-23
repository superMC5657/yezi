//! 设置页「用户画像」中的感兴趣方向状态与行内多选编辑器组件（`AffinityInterestsRow`）。

use crate::assets::YeziIcon;
use crate::components::{
    normalize_interest_seeds, ordered_categories, toggle_category, InterestChips,
};
use crate::i18n::{t, Locale};
use crate::theme::YeziTheme;
use crate::views::settings::rows::{settings_actions, SettingsButton, SettingsRow};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::v_flex;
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

/// 「感兴趣的方向」设置行：平时只列出已选方向，编辑时展开选择器。
#[derive(IntoElement)]
pub(crate) struct AffinityInterestsRow {
    /// 已选方向的名称，未选择时为空。
    summary: SharedString,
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
        summary: SharedString,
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
            summary,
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

        let (on_open, on_clear, on_toggle, on_save, on_cancel) = (
            self.on_open,
            self.on_clear,
            self.on_toggle,
            self.on_save,
            self.on_cancel,
        );
        let busy = self.busy;
        let summary = self.summary;
        let row = SettingsRow::new(t(locale, "affinity_privacy.interests_title"));
        if !self.editing {
            return row
                .when(!summary.is_empty(), |row| {
                    let full = summary.clone();
                    row.control(
                        div()
                            .id("affinity-interest-seeds")
                            .debug_selector(|| "affinity-interest-seeds".into())
                            .max_w(theme.space(320.0))
                            .truncate()
                            .text_size(theme.typography.base)
                            .text_color(theme.palette.text_secondary)
                            .tooltip(move |window, cx| {
                                Tooltip::new(full.clone())
                                    .max_w(px(300.0))
                                    .build(window, cx)
                            })
                            .child(summary),
                    )
                })
                .icon_button(
                    SettingsButton::icon_only(
                        "affinity-edit-interests-btn",
                        YeziIcon::Pencil,
                        t(locale, "affinity_privacy.select_interests_btn"),
                    )
                    .disabled(busy)
                    .on_click(move |_, window, cx| on_open(window, cx)),
                );
        }
        row.details(
            v_flex()
                .id("affinity-interests-editor")
                .w_full()
                .gap(px(8.0))
                .child(
                    InterestChips::new(self.draft, move |cat, window, cx| {
                        on_toggle(cat, window, cx);
                    })
                    .disabled(busy)
                    .id_prefix("affinity-interest-chip"),
                )
                .child(
                    settings_actions()
                        .when(!summary.is_empty(), |row| {
                            row.child(
                                SettingsButton::new(
                                    "affinity-clear-interests-btn",
                                    t(locale, "affinity_privacy.clear_interests_btn"),
                                )
                                .ghost()
                                .disabled(busy)
                                .on_click(move |_, window, cx| on_clear(window, cx)),
                            )
                        })
                        .child(
                            SettingsButton::new(
                                "affinity-cancel-interests-btn",
                                t(locale, "common.cancel"),
                            )
                            .disabled(busy)
                            .on_click(move |_, window, cx| on_cancel(window, cx)),
                        )
                        .child(
                            SettingsButton::new(
                                "affinity-save-interests-btn",
                                t(locale, "common.save"),
                            )
                            .primary()
                            .disabled(busy || !self.dirty)
                            .on_click(move |_, window, cx| on_save(window, cx)),
                        ),
                ),
        )
    }
}
