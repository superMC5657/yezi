//! 精选页顶部主推横幅（`HeroBanner`）：左文右图；内容区 `< 600px` 时自动隐藏右侧配图与同类图标。

use crate::assets::YeziIcon;
use crate::components::{
    card_description, AppIconFrame, AppIconFrameSize, InstallActionButton, InstallStatus, StarTag,
    VerifiedBadge, VerifiedBadgeSize,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, OpenModal};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::featured::reasons::category_name;
use gpui::{
    canvas, div, prelude::FluentBuilder as _, px, relative, App, ElementId, Entity,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::path::PathBuf;
use std::rc::Rc;
use yezi_core::db::FeedbackScope;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

/// 右侧“同类”小图标上限。
pub const HERO_PEER_MAX: usize = 3;
/// 隐藏右侧配图的内容区宽度阈值（与基线 `components-featured.css` `@media / container < 600px` 对齐）。
pub const HERO_VISUAL_MIN_WIDTH: f32 = 600.0;

/// 挑选同分类且星数最高的应用（不含自身）作为右侧同类小图标。
pub fn pick_hero_peers(app: &AppSummary, apps: &[AppSummary]) -> Vec<AppSummary> {
    let self_id = canonical_lookup_id(&app.core.id);
    let cat = app.core.category.trim().to_ascii_lowercase();
    let mut peers: Vec<AppSummary> = apps
        .iter()
        .filter(|a| {
            a.core.category.trim().to_ascii_lowercase() == cat
                && canonical_lookup_id(&a.core.id) != self_id
        })
        .cloned()
        .collect();
    peers.sort_by(|a, b| {
        b.core
            .stars
            .cmp(&a.core.stars)
            .then_with(|| a.core.id.cmp(&b.core.id))
    });
    peers.truncate(HERO_PEER_MAX);
    peers
}

type DismissCallback = Rc<dyn Fn(&AppSummary, FeedbackScope, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct HeroBanner {
    id: ElementId,
    app: AppSummary,
    eyebrow: SharedString,
    reason_text: Option<SharedString>,
    peers: Vec<AppSummary>,
    app_store: Entity<AppStore>,
    on_dismiss: Option<DismissCallback>,
}

impl HeroBanner {
    pub fn new(
        id: impl Into<ElementId>,
        app: AppSummary,
        eyebrow: impl Into<SharedString>,
        peers: Vec<AppSummary>,
        app_store: Entity<AppStore>,
    ) -> Self {
        Self {
            id: id.into(),
            app,
            eyebrow: eyebrow.into(),
            reason_text: None,
            peers,
            app_store,
            on_dismiss: None,
        }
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
        let initial_wide = f32::from(window.viewport_size().width) >= HERO_VISUAL_MIN_WIDTH;
        let show_visual_state =
            window.use_keyed_state("featured-hero-visual-visible", cx, |_, _| initial_wide);
        let show_visual = *show_visual_state.read(cx);

        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let st_for_probe = show_visual_state.clone();
        let width_probe = canvas(
            move |bounds, _, cx| {
                let is_wide = f32::from(bounds.size.width) >= HERO_VISUAL_MIN_WIDTH;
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

        let install_status = {
            let s = self.app_store.read(cx);
            let id = &self.app.core.id;
            let canon = canonical_lookup_id(id);
            let installed_set = s.library.installed_id_set();
            let is_installed = installed_set.contains(id) || installed_set.contains(&canon);
            let is_managed = s.library.installed_loaded.then_some(is_installed);
            let dl_task = s.downloads.get(id);
            let is_dl_active = dl_task.is_some_and(|t| t.status.is_active());
            let pct = dl_task.and_then(|t| {
                if t.status.is_active() && t.total_bytes > 0 {
                    Some(((t.downloaded_bytes.saturating_mul(100)) / t.total_bytes).min(100) as u8)
                } else {
                    None
                }
            });
            let is_installing = s.library.installing_app_ids.contains(id)
                || s.library.installing_app_ids.contains(&canon)
                || is_dl_active;
            let is_uninstalling = s.library.uninstalling_app_ids.contains(id)
                || s.library.uninstalling_app_ids.contains(&canon);
            InstallStatus::new(is_installed, is_managed, is_installing)
                .uninstalling(is_uninstalling)
                .progress_pct(pct)
        };

        let app_id = self.app.core.id.clone();
        let store_card = self.app_store.clone();
        let store_detail = self.app_store.clone();
        let store_install = self.app_store.clone();
        let store_launch = self.app_store.clone();

        let id_card = app_id.clone();
        let install_btn = InstallActionButton::new(
            SharedString::from(format!("hero-action-{}", app_id)),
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
        let icon_str = self.app.core.icon.trim();
        if !icon_str.is_empty() {
            if icon_str.starts_with("http://") || icon_str.starts_with("https://") {
                hero_icon = hero_icon.remote_url_hint(icon_str.to_string());
            } else {
                hero_icon = hero_icon.local_path(Some(PathBuf::from(icon_str)));
            }
        }

        let peers_label: SharedString = t_args(
            locale,
            "detail.similar.reason_category",
            &[("category", &category)],
        )
        .into();
        let store_peers = self.app_store.clone();
        let peers_row = (!self.peers.is_empty()).then(|| {
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.xs)
                        .child(peers_label),
                )
                .children(self.peers.into_iter().map(|peer| {
                    let peer_id = peer.core.id.clone();
                    let peer_name: SharedString = peer.core.name.clone().into();
                    let store_p = store_peers.clone();
                    let mut p_icon = AppIconFrame::new(peer.core.name.clone())
                        .app_id(peer_id.clone())
                        .size(AppIconFrameSize::Sm);
                    let p_str = peer.core.icon.trim();
                    if !p_str.is_empty() {
                        if p_str.starts_with("http://") || p_str.starts_with("https://") {
                            p_icon = p_icon.remote_url_hint(p_str.to_string());
                        } else {
                            p_icon = p_icon.local_path(Some(PathBuf::from(p_str)));
                        }
                    }
                    div()
                        .id(SharedString::from(format!("hero-peer-{}", peer_id)))
                        .p(px(3.0))
                        .rounded(theme.radii.sm)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .cursor_pointer()
                        .hover(|s| {
                            s.border_color(palette.border_highlight)
                                .bg(palette.bg_hover)
                        })
                        .tooltip(move |window, cx| {
                            Tooltip::new(peer_name.clone()).build(window, cx)
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            store_p.update(cx, |s, cx| {
                                s.open_modal(
                                    OpenModal::AppDetail {
                                        app_id: peer_id.clone(),
                                        force_refresh: false,
                                    },
                                    cx,
                                );
                            });
                        })
                        .child(p_icon)
                }))
        });

        v_flex()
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
                        this.child(
                            v_flex()
                                .flex_shrink_0()
                                .items_end()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .p(px(14.0))
                                        .rounded(theme.radii.xl)
                                        .border_1()
                                        .border_color(palette.border_subtle)
                                        .bg(palette.card_bg_subtle)
                                        .child(hero_icon),
                                )
                                .when_some(peers_row, |this, row| this.child(row)),
                        )
                    }),
            )
    }
}
