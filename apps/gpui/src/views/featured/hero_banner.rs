//! 精选页顶部主推横幅（`HeroBanner`）：左侧图标与圆环，右侧文字与操作；横幅过窄时隐藏左侧视觉区（`[layout].hero_visual_min_width`）。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{
    card_description, layout, skeleton_box, status_icon, AppIcon, AppIconFrame, AppIconFrameSize,
    InstallActionKind, RevealOnFocus as _, StarTag, VerifiedBadge, VerifiedBadgeSize,
};
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, OpenModal};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::views::featured::reasons::category_name;
use gpui::{
    canvas, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, relative,
    App, ElementId, Entity, InteractiveElement as _, IntoElement, MouseButton, ObjectFit,
    ParentElement as _, Pixels, RenderOnce, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon};
use std::rc::Rc;
use yezi_core::db::FeedbackScope;
use yezi_core::models::AppSummary;

/// 横幅最小高度（px）；加载骨架取同值，避免首屏跳动。
pub(crate) const HERO_MIN_HEIGHT: f32 = 208.0;

/// 视觉区占横幅宽度的比例。
const HERO_VISUAL_RATIO: f32 = 0.44;

/// 主图标卡边长（px）。
const HERO_ICON_CARD: f32 = 96.0;

/// 圆环直径（px）；与 Tauri 端 `HeroBanner.tsx` 的 `HERO_RINGS` 一致。
const HERO_RINGS: [f32; 3] = [152.0, 232.0, 316.0];

/// 陪衬图标的中心坐标（占视觉区的比例）与档位；与 Tauri 端的 `HERO_SATELLITES` 一致。
const HERO_SATELLITES: [(f32, f32, AppIconFrameSize); 5] = [
    (0.79, 0.27, AppIconFrameSize::Lg),
    (0.20, 0.27, AppIconFrameSize::Sm),
    (0.83, 0.74, AppIconFrameSize::Md),
    (0.21, 0.77, AppIconFrameSize::Lg),
    (0.07, 0.50, AppIconFrameSize::Sm),
];

/// 横幅宽 `width`（标准像素）时是否显示视觉区。
pub(crate) fn should_show_hero_visual(width: f32) -> bool {
    width >= layout().hero_visual_min_width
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
    companions: Vec<AppSummary>,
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
            companions: Vec::new(),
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

    /// 主图标周围的陪衬图标，取自当页货架；纯装饰，不可单独点击。
    pub fn companions(mut self, companions: Vec<AppSummary>) -> Self {
        self.companions = companions;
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
        let capability = crate::components::card_capability::available(&self.app.core.id, cx);
        let initial_wide =
            should_show_hero_visual(YeziTheme::global(cx).standard(window.viewport_size().width));
        let show_visual_state =
            window.use_keyed_state("featured-hero-visual-visible", cx, |_, _| initial_wide);
        let show_visual = *show_visual_state.read(cx);

        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let st_for_probe = show_visual_state.clone();
        let width_probe = canvas(
            move |bounds, _, cx| {
                let is_wide =
                    should_show_hero_visual(YeziTheme::global(cx).standard(bounds.size.width));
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
        let action_kind = crate::components::app_card::projected_install_action(
            &self.app.core.platforms,
            install_status,
            capability,
        );
        let action_app_id = app_id.clone();
        let hero_action_btn: gpui::AnyElement = match action_kind {
            InstallActionKind::Unknown => div()
                .id(SharedString::from(install_action_id.clone()))
                .h(theme.space(30.0))
                .px(px(12.0))
                .rounded(theme.radii.sm)
                .border_1()
                .border_color(palette.btn_secondary_border)
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.65)
                .child(skeleton_box(px(44.0).into(), px(10.0).into(), cx))
                .into_any_element(),
            InstallActionKind::Get => {
                let id_for_install = action_app_id.clone();
                h_flex()
                    .id(SharedString::from(install_action_id.clone()))
                    .debug_selector(|| "featured-hero-install".into())
                    .card_focus(palette.focus_ring, t(locale, "app.install"))
                    .h(theme.space(30.0))
                    .px(px(12.0))
                    .gap(px(6.0))
                    .items_center()
                    .justify_center()
                    .rounded(theme.radii.sm)
                    .border_1()
                    .border_color(palette.btn_primary_border)
                    .bg(palette.btn_primary_bg)
                    .text_color(palette.btn_primary_text)
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .cursor_pointer()
                    .hover(|s| s.bg(palette.btn_primary_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        store_install.update(cx, |s, cx| s.quick_install(&id_for_install, cx));
                    })
                    .child(Icon::new(YeziIcon::Zap).size(px(14.0)))
                    .child(t(locale, "app.install").to_string())
                    .into_any_element()
            }
            InstallActionKind::Managed => {
                let id_for_open = action_app_id.clone();
                let can_launch = install_status.can_launch;
                h_flex()
                    .id(SharedString::from(install_action_id.clone()))
                    .card_focus(palette.focus_ring, t(locale, "featured.ready_open"))
                    .h(theme.space(30.0))
                    .px(px(12.0))
                    .gap(px(6.0))
                    .items_center()
                    .justify_center()
                    .rounded(theme.radii.sm)
                    .border_1()
                    .border_color(palette.btn_secondary_border)
                    .bg(palette.btn_secondary_bg)
                    .text_color(palette.btn_secondary_text)
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(palette.btn_secondary_hover)
                            .border_color(palette.btn_secondary_hover_border)
                            .text_color(palette.btn_secondary_hover_text)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if can_launch {
                            store_launch.update(cx, |s, cx| s.launch_app(&id_for_open, cx));
                        } else {
                            store_detail.update(cx, |s, cx| {
                                s.open_modal(
                                    OpenModal::AppDetail {
                                        app_id: id_for_open.clone(),
                                        force_refresh: false,
                                    },
                                    cx,
                                );
                            });
                        }
                    })
                    .child(Icon::new(YeziIcon::Play).size(theme.space(18.0)))
                    .child(t(locale, "featured.ready_open").to_string())
                    .into_any_element()
            }
            InstallActionKind::Detail => {
                let id_for_detail = action_app_id.clone();
                h_flex()
                    .id(SharedString::from(install_action_id.clone()))
                    .card_focus(
                        palette.focus_ring,
                        install_status
                            .task_label(locale)
                            .unwrap_or_else(|| t(locale, "app.view_details").to_string()),
                    )
                    .debug_selector(|| "featured-hero-open-detail".into())
                    .h(theme.space(30.0))
                    .px(px(12.0))
                    .gap(px(6.0))
                    .items_center()
                    .justify_center()
                    .rounded(theme.radii.sm)
                    .border_1()
                    .border_color(palette.btn_secondary_border)
                    .bg(palette.btn_secondary_bg)
                    .text_color(palette.btn_secondary_text)
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(palette.btn_secondary_hover)
                            .border_color(palette.btn_secondary_hover_border)
                            .text_color(palette.btn_secondary_hover_text)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        store_detail.update(cx, |s, cx| {
                            s.open_modal(
                                OpenModal::AppDetail {
                                    app_id: id_for_detail.clone(),
                                    force_refresh: false,
                                },
                                cx,
                            );
                        });
                    })
                    .child(Icon::new(YeziIcon::Eye).size(px(14.0)))
                    .child(
                        install_status
                            .task_label(locale)
                            .unwrap_or_else(|| t(locale, "app.view_details").to_string()),
                    )
                    .into_any_element()
            }
            InstallActionKind::Installing | InstallActionKind::Uninstalling => {
                let lbl = if action_kind == InstallActionKind::Uninstalling {
                    t(locale, "installed.uninstalling").to_string()
                } else {
                    install_status
                        .task_label(locale)
                        .unwrap_or_else(|| t(locale, "app.installing").to_string())
                };
                h_flex()
                    .id(SharedString::from(install_action_id.clone()))
                    .h(theme.space(30.0))
                    .px(px(12.0))
                    .gap(px(6.0))
                    .items_center()
                    .justify_center()
                    .rounded(theme.radii.sm)
                    .border_1()
                    .border_color(palette.btn_secondary_border)
                    .bg(palette.btn_secondary_bg)
                    .text_color(palette.btn_secondary_text)
                    .text_size(theme.typography.base)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .cursor_default()
                    .child(status_icon(YeziIcon::LoaderCircle, px(12.0), None))
                    .child(lbl)
                    .into_any_element()
            }
        };

        let dismiss_btn = self.on_dismiss.map(|cb| {
            let app_clone = self.app.clone();
            let label = t(locale, "featured.feedback.not_interested").to_string();
            div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Button::new(SharedString::from(format!("hero-dismiss-{}", app_id)))
                        .ghost()
                        .h(theme.space(30.0))
                        .px(px(12.0))
                        .text_size(theme.typography.base)
                        .icon(Icon::new(YeziIcon::ThumbsDown).size(px(14.0)))
                        .label(label)
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            cb(&app_clone, FeedbackScope::App, window, cx);
                        }),
                )
        });

        let icon_src = self.app.core.icon.trim();
        let mut hero_icon = AppIcon::new(self.app.core.name.clone())
            .app_id(self.app.core.id.clone())
            .size(theme.space(78.0))
            .fit(ObjectFit::Contain)
            .radius(px(14.0))
            .badge_font_size(px(32.0
                * theme.ui_scale.factor()
                * theme.font_scale.factor()));
        if crate::stores::is_remote_http_url(icon_src) {
            hero_icon = hero_icon.remote_url_hint(icon_src.to_string());
        } else if !icon_src.is_empty() {
            hero_icon = hero_icon.local_path(std::path::PathBuf::from(icon_src));
        }

        #[cfg(test)]
        let title_snapshot = self.app.core.name.clone();
        #[cfg(test)]
        let reason_snapshot = self.reason_text.as_ref().map(|r| r.to_string());
        #[cfg(test)]
        let test_snapshot = self.test_snapshot;
        let visual = show_visual.then(|| {
            // 内容遮罩只裁矩形，渐变底要自己贴合横幅内侧圆角。
            let radius = theme.radii.xl - px(1.0);
            let centered = |size: Pixels| {
                div()
                    .absolute()
                    .left(relative(0.5))
                    .top(relative(0.5))
                    .ml(-size / 2.0)
                    .mt(-size / 2.0)
                    .size(size)
            };
            div()
                .id("featured-hero-visual")
                .relative()
                .w(relative(HERO_VISUAL_RATIO))
                .flex_shrink_0()
                .self_stretch()
                .overflow_hidden()
                .rounded_l(radius)
                .bg(linear_gradient(
                    90.0,
                    linear_color_stop(palette.hero_glow, 0.0),
                    linear_color_stop(palette.hero_glow.opacity(0.0), 1.0),
                ))
                .children(HERO_RINGS.iter().enumerate().map(|(i, diameter)| {
                    centered(theme.space(*diameter))
                        .rounded_full()
                        .border_1()
                        .border_color(palette.border_default)
                        .opacity(1.0 - i as f32 * 0.3)
                }))
                .children(self.companions.iter().zip(HERO_SATELLITES).map(
                    |(companion, (left, top, frame))| {
                        let size = theme.space(frame.frame_px());
                        div()
                            .absolute()
                            .left(relative(left))
                            .top(relative(top))
                            .ml(-size / 2.0)
                            .mt(-size / 2.0)
                            .rounded(theme.radii.lg)
                            .bg(palette.bg_card)
                            .child(
                                AppIconFrame::new(companion.core.name.clone())
                                    .app_id(companion.core.id.clone())
                                    .size(frame)
                                    .icon_source(&companion.core.icon),
                            )
                    },
                ))
                .child(
                    centered(theme.space(HERO_ICON_CARD))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(22.0))
                        .border_1()
                        .border_color(palette.border_default)
                        .bg(palette.bg_card)
                        .child(hero_icon),
                )
        });
        #[cfg(test)]
        let visual_rendered = visual.is_some();

        let root = v_flex()
            .id(self.id)
            .card_focus(palette.focus_ring, self.app.core.name.clone())
            .debug_selector(|| format!("featured-hero-{}", self.app.core.id))
            .w_full()
            .rounded(theme.radii.xl)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_hero_banner)
            .cursor_pointer()
            .hover(|s| {
                s.bg(palette.bg_card_hover)
                    .border_color(palette.border_highlight)
            })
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
                div()
                    .w_full()
                    .min_h(theme.space(HERO_MIN_HEIGHT))
                    .flex()
                    .when_some(visual, |this, visual| this.child(visual))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .justify_center()
                            .px(px(28.0))
                            .py(px(24.0))
                            .gap(px(8.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_color(palette.text_secondary)
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .child(
                                        Icon::new(YeziIcon::Award)
                                            .size(px(12.0))
                                            .text_color(palette.text_secondary),
                                    )
                                    .child(div().child(self.eyebrow)),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w_0()
                                    .line_height(relative(1.3))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(palette.text_primary)
                                            .text_size(theme.typography.xxl)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .child(self.app.core.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_color(palette.text_secondary)
                                            .text_size(theme.typography.xxl)
                                            .font_weight(FONT_WEIGHT_MEDIUM)
                                            .whitespace_nowrap()
                                            .child(format!("· {category}")),
                                    )
                                    .when_some(badge, |this, b| this.child(b)),
                            )
                            .child(
                                div()
                                    .max_w(px(540.0))
                                    .text_color(palette.text_secondary)
                                    .text_size(theme.typography.base)
                                    .line_height(relative(1.5))
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(desc),
                            )
                            .when_some(self.reason_text, |this, reason| {
                                this.child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_color(palette.text_secondary)
                                        .text_size(theme.typography.sm)
                                        .child(
                                            Icon::new(YeziIcon::History)
                                                .size(px(12.0))
                                                .text_color(palette.text_secondary),
                                        )
                                        .child(div().min_w_0().truncate().child(reason)),
                                )
                            })
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .mt(px(4.0))
                                    .child(hero_action_btn)
                                    .when_some(dismiss_btn, |this, btn| this.child(btn))
                                    .child(StarTag::new(self.app.core.stars)),
                            ),
                    ),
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

        root.reveal_on_focus()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 视觉区最窄、横幅最矮时，陪衬图标仍完整显示，且不压住主图标。
    #[test]
    fn hero_satellites_fit_the_smallest_visual() {
        let (w, h) = (
            layout().hero_visual_min_width * HERO_VISUAL_RATIO,
            HERO_MIN_HEIGHT,
        );
        let clearance = |center: f32, mid: f32, half: f32| (center - mid).abs() - half;
        for (left, top, frame) in HERO_SATELLITES {
            let (x, y, half) = (left * w, top * h, frame.frame_px() / 2.0);
            assert!(
                x - half >= 0.0 && x + half <= w,
                "{left} overflows horizontally"
            );
            assert!(
                y - half >= 0.0 && y + half <= h,
                "{top} overflows vertically"
            );
            let reach = half + HERO_ICON_CARD / 2.0;
            assert!(
                clearance(x, w / 2.0, reach) >= 0.0 || clearance(y, h / 2.0, reach) >= 0.0,
                "({left}, {top}) overlaps the main icon"
            );
        }
    }

    #[test]
    fn hero_visual_threshold_respects_600px_boundary() {
        assert!(!should_show_hero_visual(599.9));
        assert!(should_show_hero_visual(600.0));
        assert!(should_show_hero_visual(1000.0));
    }
}
