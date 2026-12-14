//! 全站唯一阻塞型安全门禁弹窗（`InstallConfirmDialog`）：
//! 遵循 `docs/guides/notifications.md` 形态 E，仅用于以下两类安全红线人工决策：
//! 1. 外部 `yezi://install/{id}` 深链安装授权；
//! 2. 缺失官方 SHA-256 `Checksum Manifest` 的未校验资产显式放行（保留原安装上下文重试）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::i18n::{t, Locale};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::{AppStore, InstallConfirmKind, InstallConfirmRequest};
use crate::theme::YeziTheme;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, App, Context, Entity, FocusHandle, Focusable,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex};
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
                    intro,
                    app_name,
                    repo_line,
                    source,
                    sha256,
                }
            }
            InstallConfirmKind::UnverifiedAsset { .. } => {
                let intro = t(locale, "install_confirm.unverified_intro").to_string();
                let source = t(locale, "install_confirm.unverified_source").to_string();
                InstallConfirmDisplay {
                    intro,
                    app_name,
                    repo_line,
                    source,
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
    intro: String,
    app_name: String,
    repo_line: String,
    source: String,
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
        .gap(px(16.0))
        .line_height(relative(1.5))
        .child(
            div()
                .w(px(84.0))
                .flex_shrink_0()
                .text_size(theme.typography.base)
                .text_color(palette.text_tertiary)
                .child(label.into()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(palette.text_primary)
                .when(mono, |d| {
                    d.font_family(theme.mono_font_family.clone())
                        .text_size(theme.typography.sm)
                })
                .when(!mono, |d| d.text_size(theme.typography.base))
                .child(value.into()),
        )
}

impl Render for InstallConfirmDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let fields = self.resolve_display_fields(cx);

        let title: SharedString = t(locale, "install_confirm.title").into();
        let cancel_label: SharedString = t(locale, "install_confirm.cancel").into();
        let confirm_label: SharedString = t(locale, "install_confirm.confirm").into();

        let body = v_flex()
            .w_full()
            .gap(px(16.0))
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
                    .px(px(16.0))
                    .py(px(12.0))
                    .gap(px(8.0))
                    .rounded(theme.radii.lg)
                    .bg(palette.bg_fill_control)
                    .child(info_row(
                        t(locale, "install_confirm.app_label"),
                        fields.app_name,
                        false,
                        cx,
                    ))
                    .child(info_row(
                        t(locale, "install_confirm.repo_label"),
                        fields.repo_line,
                        false,
                        cx,
                    ))
                    .child(info_row(
                        t(locale, "install_confirm.source_label"),
                        fields.source,
                        false,
                        cx,
                    ))
                    .when_some(
                        match &self.request.kind {
                            InstallConfirmKind::UnverifiedAsset { asset_name, .. } => {
                                asset_name.clone()
                            }
                            InstallConfirmKind::DeepLink => None,
                        },
                        |col, asset| {
                            col.child(info_row(
                                t(locale, "modal_copy.asset_label"),
                                asset,
                                true,
                                cx,
                            ))
                        },
                    )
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
                    .h(px(30.0))
                    .label(cancel_label)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.trigger_cancel(window, cx);
                    })),
            )
            .child(
                Button::new("yezi-install-confirm-accept")
                    .primary()
                    .h(px(30.0))
                    .label(confirm_label)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.trigger_confirm(window, cx);
                    })),
            );

        ModalShell::new("yezi-install-confirm-dialog")
            .focus_handle(self.focus_handle.clone())
            .size(ModalSize::Sm)
            .padding(px(20.0))
            .scrollable_body(false)
            .title(title)
            .on_close(cx.listener(|this, _, window, cx| {
                this.trigger_cancel(window, cx);
            }))
            .body(body)
            .footer(footer)
    }
}
