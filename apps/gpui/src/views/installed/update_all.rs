//! 「全部更新」会连续安装多个应用：先在面板里列出清单，确认后才开始。

use crate::assets::YeziIcon;
use crate::components::controls::render_vertical_scrollbar;
use crate::components::count_badge::tabular_nums;
use crate::components::flyout_menu::flyout_divider;
use crate::components::{ActionButton, AppIconFrame, AppIconFrameSize, CountBadge, FlyoutPopover};
use crate::i18n::{t, t_static, Locale};
use crate::stores::AppStore;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM};
use gpui::{
    div, px, Anchor, AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::popover::PopoverState;
use gpui_component::{h_flex, v_flex};
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{SharedUpdateItem, UpdateItem};

const ROW_HEIGHT: f32 = 36.0;
/// 清单最多露出的行数。高度取整行，末行不会被切掉一半。
const VISIBLE_ROWS: usize = 7;

/// 顶栏的「全部更新」。检查或更新进行中不能打开面板，已打开的也会收起。
pub(super) fn update_all_button(
    store: &Entity<AppStore>,
    targets: Rc<Vec<SharedUpdateItem>>,
    is_checking: bool,
    is_updating: bool,
    locale: Locale,
) -> AnyElement {
    let button = |label| ActionButton::new("installed-update-all-btn", t(locale, label)).ghost();
    if is_updating {
        return button("installed.updating_all")
            .icon(YeziIcon::LoaderCircle)
            .disabled(true)
            .into_any_element();
    }
    let trigger = button("installed.update_all");
    if is_checking {
        return trigger.disabled(true).into_any_element();
    }
    let store = store.clone();
    FlyoutPopover::new("installed-update-all", trigger, move |_, window, cx| {
        confirm_panel(&store, &targets, locale, window, cx)
    })
    .anchor(Anchor::TopRight)
    .into_any_element()
}

fn confirm_panel(
    store: &Entity<AppStore>,
    targets: &Rc<Vec<SharedUpdateItem>>,
    locale: Locale,
    window: &mut Window,
    cx: &mut Context<PopoverState>,
) -> impl IntoElement {
    let scroll = window
        .use_keyed_state("installed-update-all-scroll", cx, |_, _| {
            ScrollHandle::new()
        })
        .read(cx)
        .clone();
    let cx = &*cx;
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let title = t_static(locale, "installed.update_all_title");
    // 有滚动条时版本号再往里让一点
    let row_end = px(if targets.len() > VISIBLE_ROWS {
        16.0
    } else {
        12.0
    });
    let rows = targets.iter().map(|item| {
        let (name, icon) = target_identity(store, item, cx);
        h_flex()
            .w_full()
            .h(theme.space(ROW_HEIGHT))
            .flex_shrink_0()
            .pl(px(8.0))
            .pr(row_end)
            .gap(px(10.0))
            .child(
                AppIconFrame::new(name.clone())
                    .app_id(item.app_id.clone())
                    .icon_source(&icon)
                    .size(AppIconFrameSize::Sm),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.typography.base)
                    .text_color(palette.text_primary)
                    .child(name),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(theme.space(110.0))
                    .truncate()
                    .font_features(tabular_nums())
                    .text_size(theme.typography.xs)
                    .text_color(palette.text_tertiary)
                    .child(item.latest_version.clone()),
            )
    });
    let list_height = ROW_HEIGHT * targets.len().min(VISIBLE_ROWS) as f32;

    let popover = cx.entity();
    let cancel = {
        let popover = popover.clone();
        ActionButton::new(
            "installed-update-all-cancel",
            t(locale, "installed.cancel_confirm_tooltip"),
        )
        .ghost()
        .on_click(move |_, window, cx| popover.update(cx, |state, cx| state.dismiss(window, cx)))
    };
    let start = {
        let (store, targets) = (store.clone(), targets.clone());
        ActionButton::new(
            "installed-update-all-start",
            t(locale, "installed.update_all_start"),
        )
        .primary()
        .on_click(move |_, window, cx| {
            popover.update(cx, |state, cx| state.dismiss(window, cx));
            store.update(cx, |store, cx| {
                store.batch_update_all(targets.iter().map(Arc::as_ref), cx);
            });
        })
    };

    v_flex()
        .id("installed-update-all-panel")
        .debug_selector(|| "installed-update-all-panel".into())
        .role(Role::Dialog)
        .aria_label(title.clone())
        .w(theme.space(300.0))
        .child(
            h_flex()
                .h(theme.space(ROW_HEIGHT))
                .px(px(8.0))
                .gap(px(6.0))
                .text_size(theme.typography.base)
                .font_weight(FONT_WEIGHT_MEDIUM)
                .text_color(palette.text_primary)
                .child(title)
                .child(CountBadge::new(targets.len())),
        )
        .child(
            // 清单过长时在面板内滚动，按钮始终可见。右侧占满面板边距，滚动条不碰到版本号
            div()
                .debug_selector(|| "installed-update-all-list".into())
                .relative()
                .mr(px(-4.0))
                .h(theme.space(list_height))
                .child(
                    v_flex()
                        .id("installed-update-all-list")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .children(rows),
                )
                .child(render_vertical_scrollbar(
                    "installed-update-all-scrollbar",
                    &scroll,
                )),
        )
        .child(flyout_divider(theme))
        .child(
            h_flex()
                .p(px(4.0))
                .justify_end()
                .gap(px(6.0))
                .child(cancel)
                .child(start),
        )
}

/// 名称与图标：与列表行一致，名称优先用目录里的，图标优先用本机的。
fn target_identity(store: &Entity<AppStore>, item: &UpdateItem, cx: &App) -> (String, String) {
    let core = store
        .read(cx)
        .catalog
        .merged_by_key(&canonical_lookup_id(&item.app_id))
        .map(|summary| &summary.core);
    let filled = |text: Option<&str>| {
        text.filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
    };
    let name = filled(core.map(|core| core.name.as_str())).unwrap_or_else(|| item.app_name.clone());
    let icon = filled(item.icon.as_deref()).or_else(|| filled(core.map(|core| core.icon.as_str())));
    (name, icon.unwrap_or_default())
}
