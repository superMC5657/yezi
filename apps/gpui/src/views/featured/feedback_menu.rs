//! 精选卡片负反馈浮层菜单（「对此应用不感兴趣」/「减少此类推荐」）。

use crate::assets::YeziIcon;
use crate::components::{FlyoutMenu, FlyoutMenuItem};
use crate::i18n::{t, t_args, Locale};
use gpui::{
    div, px, Anchor, App, ElementId, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{Icon, Sizable as _};
use std::rc::Rc;
use yezi_core::db::FeedbackScope;
use yezi_core::models::AppSummary;

type DismissCallback = Rc<dyn Fn(&AppSummary, FeedbackScope, &mut Window, &mut App)>;

/// 推荐卡片右上角负反馈菜单（阻止点击冒泡至卡片详情跳转）。
#[derive(IntoElement)]
pub struct FeedbackMenu {
    id: ElementId,
    app: AppSummary,
    category_label: SharedString,
    on_dismiss: DismissCallback,
}

impl FeedbackMenu {
    pub fn new(
        id: impl Into<ElementId>,
        app: AppSummary,
        category_label: impl Into<SharedString>,
        on_dismiss: impl Fn(&AppSummary, FeedbackScope, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            app,
            category_label: category_label.into(),
            on_dismiss: Rc::new(on_dismiss),
        }
    }
}

impl RenderOnce for FeedbackMenu {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = Locale::current(cx);
        let menu_tip: SharedString = t(locale, "featured.feedback.menu").into();
        let not_interested_label: SharedString =
            t(locale, "featured.feedback.not_interested").into();
        let less_cat_label: SharedString = t_args(
            locale,
            "featured.feedback.less_category",
            &[("category", self.category_label.as_ref())],
        )
        .into();

        let app_for_item = self.app.clone();
        let cb_for_item = Rc::clone(&self.on_dismiss);
        let app_for_cat = self.app;
        let cb_for_cat = self.on_dismiss;

        let wrap_id = ElementId::NamedChild(std::sync::Arc::new(self.id.clone()), "wrap".into());
        let trigger = Button::new(self.id)
            .ghost()
            .xsmall()
            .compact()
            .w(px(24.0))
            .h(px(24.0))
            .rounded(crate::theme::YeziTheme::global(cx).radii.xs)
            .icon(Icon::new(YeziIcon::MoreHorizontal).size(px(14.0)))
            .tooltip(menu_tip);

        div()
            .id(wrap_id)
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                FlyoutMenu::new(trigger)
                    .anchor(Anchor::TopRight)
                    .min_width(px(160.0))
                    .item(FlyoutMenuItem::action(
                        not_interested_label,
                        move |_, window, cx| {
                            (cb_for_item)(&app_for_item, FeedbackScope::App, window, cx);
                        },
                    ))
                    .item(FlyoutMenuItem::action(
                        less_cat_label,
                        move |_, window, cx| {
                            (cb_for_cat)(&app_for_cat, FeedbackScope::Category, window, cx);
                        },
                    )),
            )
    }
}
