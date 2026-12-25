//! 收录页的一行：图标、名称、简介，右侧是当前状态的主要动作与更多菜单。

use super::{PendingView, RowAction};
use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{
    ActionButton, AppIconFrame, AppIconFrameSize, FlyoutMenu, FlyoutMenuItem, APP_ROW_GAP_PX,
};
use crate::i18n::{t, Locale};
use crate::stores::PendingBucket;
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, px, Anchor, AnyElement, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use yezi_core::db::custom_apps::CustomAppEntry;
use yezi_core::github::models::CatalogItem;

/// 各状态「更多」菜单里的动作。
fn menu_actions(bucket: PendingBucket, can_delete_archive: bool) -> &'static [RowAction] {
    match bucket {
        PendingBucket::Draft => &[RowAction::Edit, RowAction::Delete],
        PendingBucket::ToSubmit => &[RowAction::Link, RowAction::Revert],
        PendingBucket::Submitted => &[RowAction::Withdraw, RowAction::Delete],
        PendingBucket::Archived if can_delete_archive => &[RowAction::Duplicate, RowAction::Delete],
        PendingBucket::Archived => &[RowAction::Duplicate],
    }
}

/// 按当前语言选择简介，主语言为空时回退另一语言。
fn entry_description(item: &CatalogItem, locale: Locale) -> Option<&str> {
    let zh = item.description.trim();
    let en = item.description_en.as_deref().unwrap_or_default().trim();
    let order = if locale == Locale::EnUs {
        [en, zh]
    } else {
        [zh, en]
    };
    order.into_iter().find(|text| !text.is_empty())
}

impl PendingView {
    pub(super) fn render_entry_row(
        &self,
        entry: &CustomAppEntry,
        locale: Locale,
        theme: &YeziTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let palette = &theme.palette;
        let id = &entry.id;
        let name = match entry.item.name.trim() {
            "" => id.clone(),
            name => name.to_string(),
        };
        let description = entry_description(&entry.item, locale).unwrap_or(id);
        let row_group: SharedString = format!("pending-row-grp-{id}").into();
        let selector = format!("pending-item-{id}");
        let tooltip: SharedString = id.clone().into();
        let open_id = id.clone();

        div()
            .w_full()
            .pb(px(APP_ROW_GAP_PX))
            .child(
                h_flex()
                    .id(SharedString::from(format!("pending-row-{id}")))
                    .debug_selector(move || selector)
                    .card_focus(palette.focus_ring, name.clone())
                    .group(row_group.clone())
                    .w_full()
                    .justify_between()
                    .gap(px(12.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(theme.radii.xl)
                    .cursor_pointer()
                    .hover(|row| row.bg(palette.bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_entry(&open_id, cx)))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(10.0))
                            .child(
                                AppIconFrame::new(name.clone())
                                    .app_id(id.clone())
                                    .size(AppIconFrameSize::Md)
                                    .icon_source(&entry.item.icon),
                            )
                            .child(
                                v_flex()
                                    .id(SharedString::from(format!("pending-text-{id}")))
                                    .flex_1()
                                    .min_w_0()
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(tooltip.clone()).build(window, cx)
                                    })
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(theme.typography.md)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .group_hover(row_group, |text| text.underline())
                                            .child(name),
                                    )
                                    .child(
                                        h_flex().min_h(theme.control(18.0)).child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(description.to_string()),
                                        ),
                                    ),
                            ),
                    )
                    .child(self.render_row_actions(entry, locale, theme, cx)),
            )
            .into_any_element()
    }

    fn render_row_actions(
        &self,
        entry: &CustomAppEntry,
        locale: Locale,
        theme: &YeziTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = &entry.id;
        let busy = self.is_entry_busy(id, cx);
        let actions = h_flex()
            .flex_shrink_0()
            .gap(px(6.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if let Some((action, confirm_label)) = self.confirming_action(entry, cx) {
            let confirm_id = id.clone();
            let confirm = ActionButton::new(
                SharedString::from(format!("pending-confirm-{id}")),
                t(locale, confirm_label),
            )
            .disabled(busy)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.run_action(action, &confirm_id, cx);
                this.cancel_confirm(cx);
            }));
            return actions
                .child(if action == RowAction::Delete {
                    confirm.danger()
                } else {
                    confirm.warning()
                })
                .child(
                    ActionButton::new(
                        SharedString::from(format!("pending-confirm-cancel-{id}")),
                        t(locale, "common.cancel"),
                    )
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.cancel_confirm(cx);
                    })),
                )
                .into_any_element();
        }

        let view = cx.weak_entity();
        let items = menu_actions(self.active_bucket, entry.can_delete_archive)
            .iter()
            .map(|&action| {
                let (view, id) = (view.clone(), id.clone());
                let token = entry.version_token.clone();
                let item = FlyoutMenuItem::action(t(locale, action.label()), move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.choose_action(action, &id, &token, cx));
                })
                .icon(action.icon());
                if action == RowAction::Delete {
                    item.danger()
                } else {
                    item
                }
            })
            .collect();
        actions
            .children(self.render_primary_action(entry, busy, locale, cx))
            .child(
                FlyoutMenu::new(
                    Button::new(SharedString::from(format!("pending-more-{id}")))
                        .ghost()
                        .xsmall()
                        .size(theme.control(28.0))
                        .disabled(busy)
                        .debug_selector({
                            let selector = format!("pending-more-{id}");
                            move || selector
                        })
                        .icon(Icon::new(YeziIcon::MoreHorizontal).size(px(14.0)))
                        .tooltip(t(locale, "installed.more_options")),
                )
                .anchor(Anchor::TopRight)
                .min_width(px(180.0))
                .items(items),
            )
            .into_any_element()
    }

    /// 草稿收录、本地收录去提交，已提交与归档打开已有的 Issue。
    fn render_primary_action(
        &self,
        entry: &CustomAppEntry,
        busy: bool,
        locale: Locale,
        cx: &Context<Self>,
    ) -> Option<ActionButton> {
        let button = |label| {
            let id = SharedString::from(format!("pending-primary-{}", entry.id));
            ActionButton::new(id, t(locale, label)).disabled(busy)
        };
        let run = |action| {
            let id = entry.id.clone();
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.run_action(action, &id, cx);
            })
        };
        Some(match self.active_bucket {
            PendingBucket::Draft => {
                button("pending.collect_local").on_click(run(RowAction::Collect))
            }
            PendingBucket::ToSubmit => button("pending.pr.submit_pr")
                .tooltip(t(locale, "pending.pr.prefill_hint"))
                .on_click(run(RowAction::Submit)),
            PendingBucket::Submitted | PendingBucket::Archived => {
                let url = entry.pr_url.as_deref()?.trim().to_string();
                if url.is_empty() {
                    return None;
                }
                button("pending.pr.open_pr")
                    .tooltip(url.clone())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        crate::utils::external::open_external_url(&url, cx);
                    })
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::pending::draft_model::make_blank_draft_item;

    #[test]
    fn archived_delete_requires_delisting() {
        for allowed in [false, true] {
            assert_eq!(
                menu_actions(PendingBucket::Archived, allowed).contains(&RowAction::Delete),
                allowed
            );
        }
    }

    #[test]
    fn description_follows_locale_and_falls_back_to_the_other_language() {
        let mut item = make_blank_draft_item();
        assert_eq!(entry_description(&item, Locale::ZhCn), None);
        item.description_en = Some(" English ".into());
        assert_eq!(entry_description(&item, Locale::ZhCn), Some("English"));
        item.description = "中文".into();
        assert_eq!(entry_description(&item, Locale::ZhCn), Some("中文"));
        assert_eq!(entry_description(&item, Locale::EnUs), Some("English"));
    }
}
