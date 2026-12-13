//! 精选页顶部主推横幅（`HeroBanner`）：左文右图；内容区 `< 600px` 时自动隐藏右侧配图。

use crate::assets::YeziIcon;
use crate::components::{
    card_description, AppIconFrame, AppIconFrameSize, InstallActionButton, StarTag, VerifiedBadge,
    VerifiedBadgeSize,
};
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, OpenModal};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::featured::reasons::category_name;
use gpui::{
    canvas, div, prelude::FluentBuilder as _, px, relative, App, ElementId, Entity,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::rc::Rc;
use yezi_core::db::FeedbackScope;
use yezi_core::models::AppSummary;

/// 隐藏右侧配图的内容区宽度阈值（容器宽度低于该值时隐藏）。
pub const HERO_VISUAL_MIN_WIDTH: f32 = 600.0;

pub(crate) fn should_show_hero_visual(width: f32) -> bool {
    width >= HERO_VISUAL_MIN_WIDTH
}

#[cfg(test)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeroBannerTestSnapshot {
    pub(crate) title: String,
    pub(crate) reason_text: Option<String>,
    pub(crate) show_visual: bool,
    pub(crate) visual_rendered: bool,
    pub(crate) install_action_id: String,
}

type DismissCallback = Rc<dyn Fn(&AppSummary, FeedbackScope, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct HeroBanner {
    id: ElementId,
    app: AppSummary,
    eyebrow: SharedString,
    reason_text: Option<SharedString>,
    app_store: Entity<AppStore>,
    on_dismiss: Option<DismissCallback>,
    #[cfg(test)]
    test_snapshot: Option<Rc<std::cell::RefCell<Option<HeroBannerTestSnapshot>>>>,
}

impl HeroBanner {
    pub fn new(
        id: impl Into<ElementId>,
        app: AppSummary,
        eyebrow: impl Into<SharedString>,
        app_store: Entity<AppStore>,
    ) -> Self {
        Self {
            id: id.into(),
            app,
            eyebrow: eyebrow.into(),
            reason_text: None,
            app_store,
            on_dismiss: None,
            #[cfg(test)]
            test_snapshot: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_snapshot(
        mut self,
        slot: Rc<std::cell::RefCell<Option<HeroBannerTestSnapshot>>>,
    ) -> Self {
        self.test_snapshot = Some(slot);
        self
    }

    pub fn reason_text(mut self, reason: Option<String>) -> Self {
        self.reason_text = reason.map(SharedString::from);
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&AppSummary, FeedbackScope, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for HeroBanner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let initial_wide = should_show_hero_visual(f32::from(window.viewport_size().width));
        let show_visual_state =
            window.use_keyed_state("featured-hero-visual-visible", cx, |_, _| initial_wide);
        let show_visual = *show_visual_state.read(cx);

        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let st_for_probe = show_visual_state.clone();
        let width_probe = canvas(
            move |bounds, _, cx| {
                let is_wide = should_show_hero_visual(f32::from(bounds.size.width));
                if *st_for_probe.read(cx) != is_wide {
                    let st = st_for_probe.clone();
                    cx.defer(move |cx| {
                        st.update(cx, |flag, cx| {
                            if *flag != is_wide {
                                *flag = is_wide;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .w_full()
        .h(px(0.0));

        let desc: SharedString =
            card_description(&self.app, locale, t(locale, "trends.no_desc")).into();
        let category = category_name(locale, &self.app.core.category);
        let badge = VerifiedBadge::from_app(
            self.app.core.is_verified,
            self.app.core.source.as_deref(),
            self.app.core.status.as_deref(),
        )
        .map(|b| b.size(VerifiedBadgeSize::Sm));

        self.app_store
            .read(cx)
            .track_task(&self.app.core.id, window);
        let install_status = self.app_store.read(cx).install_status(&self.app.core.id);

        let app_id = self.app.core.id.clone();
        let store_card = self.app_store.clone();
        let store_detail = self.app_store.clone();
        let store_install = self.app_store.clone();
        let store_launch = self.app_store.clone();

        let id_card = app_id.clone();
        let install_action_id = format!("hero-action-{}", app_id);
        let install_btn = InstallActionButton::new(
            SharedString::from(install_action_id.clone()),
            app_id.clone(),
            self.app.core.name.clone(),
            self.app.core.platforms.clone(),
            install_status,
        )
        .on_open_detail(move |id, _, cx| {
            store_detail.update(cx, |s, cx| {
                s.open_modal(
                    OpenModal::AppDetail {
                        app_id: id.to_string(),
                        force_refresh: false,
                    },
                    cx,
                );
            });
        })
        .on_quick_install(move |id, _, cx| {
            store_install.update(cx, |s, cx| s.quick_install(id, cx));
        })
        .on_launch(move |id, _, cx| {
            store_launch.update(cx, |s, cx| s.launch_app(id, cx));
        });

        let dismiss_btn = self.on_dismiss.map(|cb| {
            let app_clone = self.app.clone();
            let label = t(locale, "featured.feedback.not_interested").to_string();
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Button::new(SharedString::from(format!("hero-dismiss-{}", app_id)))
                        .ghost()
                        .small()
                        .compact()
                        .icon(Icon::new(YeziIcon::ThumbsDown).size(px(13.0)))
                        .label(label)
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            cb(&app_clone, FeedbackScope::App, window, cx);
                        }),
                )
        });

        let mut hero_icon = AppIconFrame::new(self.app.core.name.clone())
            .app_id(self.app.core.id.clone())
            .size(AppIconFrameSize::Lg);
        hero_icon = hero_icon.icon_source(&self.app.core.icon);

        #[cfg(test)]
        let title_snapshot = self.app.core.name.clone();
        #[cfg(test)]
        let reason_snapshot = self.reason_text.as_ref().map(|r| r.to_string());
        #[cfg(test)]
        let test_snapshot = self.test_snapshot;
        let mut visual_rendered = false;

        let root = v_flex()
            .id(self.id)
            .w_full()
            .rounded(theme.radii.xl)
            .border_1()
            .border_color(palette.border_default)
            .bg(palette.bg_hero_banner)
            .cursor_pointer()
            .hover(|s| s.border_color(palette.border_highlight))
            .on_click(move |_, _, cx| {
                store_card.update(cx, |s, cx| {
                    s.open_modal(
                        OpenModal::AppDetail {
                            app_id: id_card.clone(),
                            force_refresh: false,
                        },
                        cx,
                    );
                });
            })
            .child(width_probe)
            .child(
                h_flex()
                    .w_full()
                    .p(px(20.0))
                    .gap(px(20.0))
                    .items_center()
                    .justify_between()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .text_color(palette.text_tertiary)
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child(
                                        Icon::new(YeziIcon::Sparkles)
                                            .size(px(12.0))
                                            .text_color(palette.brand_primary),
                                    )
                                    .child(div().child(self.eyebrow)),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(palette.text_primary)
                                            .text_size(theme.typography.xl)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .child(self.app.core.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_color(palette.text_tertiary)
                                            .text_size(theme.typography.sm)
                                            .whitespace_nowrap()
                                            .child(format!("· {category}")),
                                    )
                                    .when_some(badge, |this, b| this.child(b)),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_secondary)
                                    .text_size(theme.typography.base)
                                    .line_height(relative(1.45))
                                    .line_clamp(2)
                                    .child(desc),
                            )
                            .when_some(self.reason_text, |this, reason| {
                                this.child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_color(palette.text_tertiary)
                                        .text_size(theme.typography.xs)
                                        .child(
                                            Icon::new(YeziIcon::Sparkles)
                                                .size(px(12.0))
                                                .text_color(palette.text_tertiary),
                                        )
                                        .child(div().min_w_0().truncate().child(reason)),
                                )
                            })
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .pt(px(4.0))
                                    .child(install_btn)
                                    .when_some(dismiss_btn, |this, btn| this.child(btn))
                                    .child(StarTag::new(self.app.core.stars)),
                            ),
                    )
                    .when(show_visual, |this| {
                        visual_rendered = true;
                        this.child(
                            div()
                                .id("featured-hero-visual")
                                .flex_shrink_0()
                                .p(px(14.0))
                                .rounded(theme.radii.xl)
                                .border_1()
                                .border_color(palette.border_subtle)
                                .bg(palette.card_bg_subtle)
                                .child(hero_icon),
                        )
                    }),
            );

        #[cfg(test)]
        if let Some(slot) = test_snapshot {
            *slot.borrow_mut() = Some(HeroBannerTestSnapshot {
                title: title_snapshot,
                reason_text: reason_snapshot,
                show_visual,
                visual_rendered,
                install_action_id,
            });
        }

        root
    }
}

#[cfg(test)]
mod tests {
    use super::should_show_hero_visual;

    #[test]
    fn hero_visual_threshold_respects_600px_boundary() {
        assert!(!should_show_hero_visual(599.9));
        assert!(should_show_hero_visual(600.0));
        assert!(should_show_hero_visual(1000.0));
    }
}
