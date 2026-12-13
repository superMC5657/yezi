//! 全站唯一阻塞型安全门禁弹窗（`InstallConfirmDialog`）：
//! 遵循 `docs/guides/notifications.md` 形态 E，仅用于以下两类安全红线人工决策：
//! 1. 外部 `yezi://install/{id}` 深链安装授权；
//! 2. 缺失官方 SHA-256 `Checksum Manifest` 的未校验资产显式放行（保留原安装上下文重试）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::i18n::{t, Locale};
use crate::modals::ModalShell;
use crate::stores::{AppStore, InstallConfirmKind, InstallConfirmRequest};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, App, Context, Entity, FocusHandle, Focusable,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppDetail;

pub type InstallConfirmCallback = Rc<dyn Fn(&InstallConfirmRequest, &mut Window, &mut App)>;
pub type InstallCancelCallback = Rc<dyn Fn(&InstallConfirmRequest, &mut Window, &mut App)>;

/// 安全门禁确认弹窗视图。
pub struct InstallConfirmDialog {
    app_store: Entity<AppStore>,
    request: InstallConfirmRequest,
    detail: Option<AppDetail>,
    focus_handle: FocusHandle,
    on_confirm: Option<InstallConfirmCallback>,
    on_cancel: Option<InstallCancelCallback>,
}

impl Focusable for InstallConfirmDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl InstallConfirmDialog {
    pub fn new(
        app_store: Entity<AppStore>,
        request: InstallConfirmRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let mut dialog = Self {
            app_store,
            request,
            detail: None,
            focus_handle,
            on_confirm: None,
            on_cancel: None,
        };
        dialog.maybe_load_deeplink_detail(window, cx);
        dialog
    }

    /// 注入自定义确认与取消回调（便于单测与宿主直接断言上下文回传）。
    pub fn set_callbacks(
        &mut self,
        on_confirm: impl Fn(&InstallConfirmRequest, &mut Window, &mut App) + 'static,
        on_cancel: impl Fn(&InstallConfirmRequest, &mut Window, &mut App) + 'static,
    ) {
        self.on_confirm = Some(Rc::new(on_confirm));
        self.on_cancel = Some(Rc::new(on_cancel));
    }

    pub fn request(&self) -> &InstallConfirmRequest {
        &self.request
    }

    fn maybe_load_deeplink_detail(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.request.kind, InstallConfirmKind::DeepLink) {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let app_id = self.request.app_id.clone();
        spawn_core(
            cx,
            async move { core.detail().get_app_details(&app_id, false).await },
            |this, res, cx| {
                if let Ok(detail) = res {
                    this.detail = Some(detail);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn resolve_display_fields(&self, cx: &App) -> InstallConfirmDisplay {
        let locale = Locale::current(cx);
        let store = self.app_store.read(cx);
        let summary = store.catalog.find_by_id(&self.request.app_id);

        let app_name = self
            .detail
            .as_ref()
            .map(|d| d.core.name.clone())
            .or_else(|| summary.map(|s| s.core.name.clone()))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.request.app_id.clone());

        let repo_line = {
            let canon = canonical_lookup_id(&self.request.app_id);
            if canon.is_empty() {
                self.request.app_id.clone()
            } else {
                canon
            }
        };

        match &self.request.kind {
            InstallConfirmKind::DeepLink => {
                let intro = t(locale, "install_confirm.deeplink_intro").to_string();
                let source = self
                    .detail
                    .as_ref()
                    .and_then(|d| {
                        d.core
                            .forge_host
                            .as_deref()
                            .or(d.core.forge.as_deref())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                    })
                    .or_else(|| {
                        summary.and_then(|s| {
                            s.core
                                .forge_host
                                .as_deref()
                                .or(s.core.forge.as_deref())
                                .map(str::trim)
                                .filter(|v| !v.is_empty())
                                .map(str::to_string)
                        })
                    })
                    .unwrap_or_else(|| t(locale, "install_confirm.unknown_source").to_string());
                let sha256 = self.detail.as_ref().and_then(|d| {
                    d.releases
                        .iter()
                        .find(|r| r.recommended)
                        .or_else(|| d.releases.first())
                        .and_then(|r| r.sha256.clone())
                        .filter(|s| !s.trim().is_empty())
                });
                InstallConfirmDisplay {
                    tone: NoticeTone::Info,
                    intro,
                    app_name,
                    repo_line,
                    source,
                    asset_name: None,
                    sha256,
                }
            }
            InstallConfirmKind::UnverifiedAsset { asset_name, .. } => {
                let intro = t(locale, "install_confirm.unverified_intro").to_string();
                let source = t(locale, "install_confirm.unverified_source").to_string();
                InstallConfirmDisplay {
                    tone: NoticeTone::Warning,
                    intro,
                    app_name,
                    repo_line,
                    source,
                    asset_name: asset_name.clone().filter(|s| !s.trim().is_empty()),
                    sha256: None,
                }
            }
        }
    }

    pub fn trigger_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let req = self.request.clone();
        if let Some(cb) = self.on_cancel.clone() {
            cb(&req, window, cx);
            return;
        }
        self.app_store.update(cx, |store, cx| {
            store.cancel_install_confirm(&req, cx);
        });
    }

    pub fn trigger_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let req = self.request.clone();
        if let Some(cb) = self.on_confirm.clone() {
            cb(&req, window, cx);
            return;
        }
        self.app_store.update(cx, |store, cx| {
            store.confirm_install_from_gate(&req, cx);
        });
    }
}

struct InstallConfirmDisplay {
    tone: NoticeTone,
    intro: String,
    app_name: String,
    repo_line: String,
    source: String,
    asset_name: Option<String>,
    sha256: Option<String>,
}

fn info_row(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    mono: bool,
    cx: &App,
) -> impl IntoElement {
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    h_flex()
        .w_full()
        .items_start()
        .gap(px(8.0))
        .text_size(theme.typography.sm)
        .line_height(relative(1.5))
        .child(
            div()
                .flex_shrink_0()
                .text_color(palette.text_tertiary)
                .font_weight(FONT_WEIGHT_MEDIUM)
                .child(label.into()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(palette.text_primary)
                .when(mono, |d| d.font_family(theme.mono_font_family.clone()))
                .child(value.into()),
        )
}

impl Render for InstallConfirmDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let fields = self.resolve_display_fields(cx);
        let tone_colors = fields.tone.colors(palette);

        let title: SharedString = t(locale, "install_confirm.title").into();
        let cancel_label: SharedString = t(locale, "install_confirm.cancel").into();
        let confirm_label: SharedString = t(locale, "install_confirm.confirm").into();
        let is_unverified = matches!(
            self.request.kind,
            InstallConfirmKind::UnverifiedAsset { .. }
        );

        let header = h_flex()
            .w_full()
            .px(px(22.0))
            .py(px(16.0))
            .gap(px(10.0))
            .items_center()
            .child(
                div()
                    .size(px(28.0))
                    .rounded(theme.radii.sm)
                    .bg(tone_colors.background)
                    .border_1()
                    .border_color(tone_colors.border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(
                        Icon::new(if is_unverified {
                            YeziIcon::ShieldAlert
                        } else {
                            YeziIcon::ShieldCheck
                        })
                        .size(px(15.0))
                        .text_color(tone_colors.icon),
                    ),
            )
            .child(
                div()
                    .text_color(palette.text_primary)
                    .text_size(theme.typography.xl)
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .child(title),
            );

        let body = v_flex()
            .w_full()
            .gap(px(12.0))
            .child(
                div()
                    .text_color(palette.text_secondary)
                    .text_size(theme.typography.base)
                    .line_height(relative(1.6))
                    .child(fields.intro),
            )
            .child(
                v_flex()
                    .w_full()
                    .p(px(12.0))
                    .gap(px(6.0))
                    .rounded(theme.radii.md)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.card_bg_subtle)
                    .child(info_row(
                        t(locale, "install_confirm.app_label"),
                        fields.app_name,
                        false,
                        cx,
                    ))
                    .child(info_row(
                        t(locale, "install_confirm.repo_label"),
                        fields.repo_line,
                        true,
                        cx,
                    ))
                    .child(info_row(
                        t(locale, "install_confirm.source_label"),
                        fields.source,
                        false,
                        cx,
                    ))
                    .when_some(fields.asset_name, |col, asset| {
                        col.child(info_row(
                            t(locale, "modal_copy.asset_label"),
                            asset,
                            true,
                            cx,
                        ))
                    })
                    .when_some(fields.sha256, |col, sha| {
                        col.child(info_row(
                            t(locale, "install_confirm.sha256_label"),
                            sha,
                            true,
                            cx,
                        ))
                    }),
            );

        let footer = h_flex()
            .w_full()
            .justify_end()
            .items_center()
            .gap(px(8.0))
            .child(
                Button::new("yezi-install-confirm-cancel")
                    .secondary()
                    .small()
                    .label(cancel_label)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.trigger_cancel(window, cx);
                    })),
            )
            .child({
                let btn = Button::new("yezi-install-confirm-accept")
                    .small()
                    .label(confirm_label)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.trigger_confirm(window, cx);
                    }));
                if is_unverified {
                    btn.warning()
                } else {
                    btn.primary()
                }
            });

        ModalShell::new("yezi-install-confirm-dialog")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(480.0))
            .padding(px(22.0))
            .scrollable_body(false)
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}
