//! 精选页货架单卡（`ShelfCard`）：含可解释推荐理由注脚与右上角负反馈菜单。

use crate::components::{
    card_description, AppIconFrame, AppIconFrameSize, InstallActionButton, InstallStatus, StarTag,
    VerifiedBadge, VerifiedBadgeSize,
};
use crate::i18n::{t, Locale};
use crate::stores::{AppStore, OpenModal};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::featured::feedback_menu::FeedbackMenu;
use crate::views::featured::reasons::category_name;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, App, ElementId, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{h_flex, v_flex};
use std::path::PathBuf;
use std::rc::Rc;
use yezi_core::db::FeedbackScope;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

/// 每个推荐货架展示的卡片数上限，与后端 `SHELF_SIZE = 4` 对齐。
pub const SHELF_CARD_MAX: usize = 4;

type DismissHandler = Rc<dyn Fn(&AppSummary, FeedbackScope, &mut Window, &mut App)>;

/// 精选货架卡片：纵向排布，整卡点击打开详情，主操作与反馈菜单不冒泡。
#[derive(IntoElement)]
pub struct ShelfCard {
    id: ElementId,
    app: AppSummary,
    reason_text: Option<SharedString>,
    app_store: Entity<AppStore>,
    on_dismiss: Option<DismissHandler>,
}

impl ShelfCard {
    pub fn new(id: impl Into<ElementId>, app: AppSummary, app_store: Entity<AppStore>) -> Self {
        Self {
            id: id.into(),
            app,
            reason_text: None,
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

impl RenderOnce for ShelfCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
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

        let mut icon = AppIconFrame::new(self.app.core.name.clone())
            .app_id(self.app.core.id.clone())
            .size(AppIconFrameSize::Lg);
        let icon_str = self.app.core.icon.trim();
        if !icon_str.is_empty() {
            if icon_str.starts_with("http://") || icon_str.starts_with("https://") {
                icon = icon.remote_url_hint(icon_str.to_string());
            } else {
                icon = icon.local_path(Some(PathBuf::from(icon_str)));
            }
        }

        let app_id = self.app.core.id.clone();
        let store_card = self.app_store.clone();
        let store_detail = self.app_store.clone();
        let store_install = self.app_store.clone();
        let store_launch = self.app_store.clone();

        let id_detail = app_id.clone();
        let id_install = app_id.clone();
        let id_launch = app_id.clone();

        let install_btn = InstallActionButton::new(
            SharedString::from(format!("shelf-install-{}", app_id)),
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
            let _ = &id_install;
            store_install.update(cx, |s, cx| s.quick_install(id, cx));
        })
        .on_launch(move |id, _, cx| {
            let _ = &id_launch;
            store_launch.update(cx, |s, cx| s.launch_app(id, cx));
        });

        let feedback_menu = self.on_dismiss.map(|cb| {
            FeedbackMenu::new(
                SharedString::from(format!("shelf-feedback-{}", app_id)),
                self.app.clone(),
                category.clone(),
                move |app, scope, window, cx| cb(app, scope, window, cx),
            )
        });

        let sub_text: SharedString = format!("{} · {}", self.app.core.owner, category).into();

        v_flex()
            .id(self.id)
            .w_full()
            .min_w_0()
            .p(px(14.0))
            .gap(px(8.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_default)
            .bg(palette.bg_card)
            .cursor_pointer()
            .hover(|s| {
                s.bg(palette.bg_hover)
                    .border_color(palette.border_highlight)
            })
            .on_click(move |_, _, cx| {
                store_card.update(cx, |s, cx| {
                    s.open_modal(
                        OpenModal::AppDetail {
                            app_id: id_detail.clone(),
                            force_refresh: false,
                        },
                        cx,
                    );
                });
            })
            .child(
                h_flex()
                    .items_center()
                    .gap(px(10.0))
                    .min_w_0()
                    .child(icon)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(palette.text_primary)
                                            .text_size(theme.typography.base)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .child(self.app.core.name.clone()),
                                    )
                                    .when_some(badge, |this, b| this.child(b)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(palette.text_tertiary)
                                    .text_size(theme.typography.xs)
                                    .child(sub_text),
                            ),
                    )
                    .when_some(feedback_menu, |this, menu| this.child(menu)),
            )
            .child(
                div()
                    .min_h(px(36.0))
                    .text_color(palette.text_secondary)
                    .text_size(theme.typography.sm)
                    .line_height(relative(1.4))
                    .line_clamp(2)
                    .child(desc),
            )
            .when_some(self.reason_text, |this, reason| {
                this.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.xs)
                        .child(reason),
                )
            })
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .pt(px(2.0))
                    .child(StarTag::new(self.app.core.stars))
                    .child(install_btn),
            )
    }
}
