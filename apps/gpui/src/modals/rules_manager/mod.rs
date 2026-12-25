//! 版本控制规则管理弹窗（`RulesManagerModal`）。
//!
//! 严格遵守：
//! - `docs/guides/count-display.md`：标题不挂数字角标，数量落在 5 个分段 Tab 的 `<CountLabel>` 上；
//! - 所有规则操作结果仅在弹窗页脚 `<InlineNotice>` 反馈，绝不向右下角写入全局 `Toast`。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppIconFrame, AppIconFrameSize, EmptyState, FeedbackState, FlyoutMenu, FlyoutMenuItem,
    InlineNotice, InlineNoticeSize, SegmentedControl, SegmentedOption, SegmentedSize, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::AppStore;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::strip_version_prefix;
use crate::views::installed::manage_model::resolve_installed_app_name;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AnyWindowHandle, App, AppContext as _,
    Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::HashMap;
use std::sync::Arc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{AppSummary, InstalledApp, UpdateItem, UpdateRule, WatchDismissedEntry};

mod model;
mod view;

#[cfg(test)]
mod tests;

pub use model::*;

pub struct RulesManagerModal {
    app_store: Entity<AppStore>,
    rules_tab: RulesTab,
    search_input: Entity<InputState>,
    filter_query: String,
    is_add_open: bool,
    selected_installed_id: Option<String>,
    custom_id_input: Entity<InputState>,
    rule_type: ManualRuleType,
    skip_version_input: Entity<InputState>,
    is_submitting: bool,
    notice: Entity<FeedbackState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for RulesManagerModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RulesManagerModal {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::current(cx);
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "rules.search_placeholder"))
        });
        let custom_id_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(locale, "rules.form_custom_input_placeholder"))
        });
        let skip_version_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(locale, "rules.form_skip_version_placeholder"))
        });
        let notice = cx.new(|_| FeedbackState::new());

        let sub_search = cx.subscribe_in(
            &search_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.filter_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_store = cx.observe(&app_store, |_, _, cx| cx.notify());
        let sub_notice = cx.observe(&notice, |_, _, cx| cx.notify());
        let mut modal = Self {
            app_store,
            rules_tab: RulesTab::All,
            search_input,
            filter_query: String::new(),
            is_add_open: false,
            selected_installed_id: None,
            custom_id_input,
            rule_type: ManualRuleType::Frozen,
            skip_version_input,
            is_submitting: false,
            notice,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![sub_search, sub_store, sub_notice],
        };
        modal.refresh_from_core(cx);
        modal
    }

    pub fn notice_entity(&self) -> &Entity<FeedbackState> {
        &self.notice
    }

    pub fn set_tab(&mut self, tab: RulesTab, cx: &mut Context<Self>) {
        if self.rules_tab != tab {
            self.rules_tab = tab;
            cx.notify();
        }
    }

    pub fn refresh_from_core(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let social = core.social();
        self.app_store
            .update(cx, |s, cx| s.refresh_update_rules(cx));
        crate::app_runtime::spawn_core_with(
            cx,
            self.app_store.downgrade(),
            async move {
                core.blocking(move || social.get_dismissed_watch_notifications())
                    .await
            },
            |store, result, cx| {
                if let Ok(dismissed) = result {
                    store.library.dismissed_watches = dismissed;
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn show_success_notice(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice.update(cx, |n, cx| n.show_success(text, cx));
    }

    fn show_error_notice(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice.update(cx, |n, cx| n.show_error(text, cx));
    }

    /// Rules modal writes share the store's per-app queue; only the modal shows inline feedback.
    pub fn set_rule_frozen(&mut self, app_id: &str, frozen: bool, cx: &mut Context<Self>) -> bool {
        self.set_rule_frozen_with(app_id, frozen, None, cx)
    }

    fn set_rule_frozen_with(
        &mut self,
        app_id: &str,
        frozen: bool,
        reset: Option<gpui::AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) -> bool {
        let message = if frozen {
            "rules.frozen_notice_success"
        } else {
            "rules.unlock_notice_success"
        };
        let id = app_id.to_owned();
        self.persist_rule_with_feedback(
            app_id,
            move |updates, id| updates.set_app_frozen(id, frozen),
            move |locale| t_args(locale, message, &[("id", &id)]),
            reset,
            cx,
        )
    }

    pub fn set_rule_skip_version(
        &mut self,
        app_id: &str,
        version: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.set_rule_skip_version_with(app_id, version, None, cx)
    }

    fn set_rule_skip_version_with(
        &mut self,
        app_id: &str,
        version: Option<&str>,
        reset: Option<gpui::AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = app_id.to_owned();
        let version = version.map(str::to_owned);
        let requested = version.clone();
        self.persist_rule_with_feedback(
            app_id,
            move |updates, id| updates.set_app_skip_version(id, requested.as_deref()),
            move |locale| match version {
                Some(version) => t_args(
                    locale,
                    "rules.notice_skip_success",
                    &[("id", &id), ("version", &version)],
                ),
                None => t_args(locale, "rules.restore_notice_success", &[("id", &id)]),
            },
            reset,
            cx,
        )
    }

    fn persist_rule_with_feedback(
        &mut self,
        app_id: &str,
        change: impl FnOnce(yezi_core::services::UpdatesFacade, &str) -> yezi_core::AppResult<bool>
            + Send
            + 'static,
        message: impl FnOnce(Locale) -> String + 'static,
        reset: Option<gpui::AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = self.app_store.update(cx, |store, cx| {
            store.persist_rule_change(app_id.to_owned(), change, cx)
        });
        let Some(result) = result else {
            self.show_error_notice(
                t_args(
                    Locale::current(cx),
                    "rules.notice_save_failed",
                    &[("error", "core unavailable")],
                ),
                cx,
            );
            return false;
        };
        if reset.is_some() {
            self.is_submitting = true;
            cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let result = result
                .await
                .unwrap_or_else(|error| Err(yezi_core::AppError::new(error.to_string())));
            let succeeded = result.is_ok();
            let _ = this.update(cx, |modal, cx| {
                if reset.is_some() {
                    modal.is_submitting = false;
                }
                let locale = Locale::current(cx);
                match result {
                    Ok(_) => modal.show_success_notice(message(locale), cx),
                    Err(error) => modal.show_error_notice(
                        t_args(
                            locale,
                            "rules.notice_save_failed",
                            &[("error", &error.to_string())],
                        ),
                        cx,
                    ),
                }
                cx.notify();
            });
            if let Some(handle) = reset.filter(|_| succeeded) {
                let _ = cx.update_window(handle, |_, window, cx| {
                    let _ = this.update(cx, |modal, cx| modal.reset_add_form(window, cx));
                });
            }
        })
        .detach();
        true
    }

    /// 隐藏/取消隐藏规则变更（取消隐藏时异步刷新 `CatalogStore.full_catalog_apps` 与本地库，零全局 Toast）。
    pub fn set_rule_hidden(&mut self, app_id: &str, hidden: bool, cx: &mut Context<Self>) {
        self.set_rule_hidden_with(app_id, hidden, None, cx);
    }

    /// 同 [`Self::set_rule_hidden`]；`reset_form` 给定时仅在异步写入成功后才收起并清空新增表单，
    /// 失败则保留用户输入以便重试。
    fn set_rule_hidden_with(
        &mut self,
        app_id: &str,
        hidden: bool,
        reset_form: Option<AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        let locale = Locale::current(cx);
        let Some(global) = YeziGlobal::try_global(cx) else {
            self.show_error_notice(
                t_args(
                    locale,
                    "rules.notice_save_failed",
                    &[("error", "core unavailable")],
                ),
                cx,
            );
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = app_id.to_string();
        self.is_submitting = true;
        cx.notify();
        let baseline = self.app_store.read(cx).entry_refresh_sequences();
        let modal = cx.weak_entity();
        crate::app_runtime::spawn_core_with(
            cx,
            self.app_store.downgrade(),
            async move {
                let db_core = Arc::clone(&core);
                let id = id_owned.clone();
                let custom = core
                    .blocking(move || {
                        db_core.updates().set_app_hidden(&id, hidden)?;
                        db_core.custom().list_custom_apps(true)
                    })
                    .await?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((id_owned, custom, catalog))
            },
            move |store, res, cx| {
                let feedback = res.map(|(id, custom, catalog)| {
                    store.refresh_update_rules(cx);
                    store.refresh_updates_after_rule(cx);
                    store.apply_hidden_snapshot(baseline, custom, catalog, cx);
                    cx.notify();
                    id
                });
                let _ = modal.update(cx, |this, cx| {
                    this.is_submitting = false;
                    let locale = Locale::current(cx);
                    match feedback {
                        Ok(id) => {
                            if let Some(wh) = reset_form {
                                this.is_add_open = false;
                                this.selected_installed_id = None;
                                let inputs = [
                                    this.custom_id_input.clone(),
                                    this.skip_version_input.clone(),
                                ];
                                let _ = wh.update(cx, |_, window, cx| {
                                    for input in &inputs {
                                        input.update(cx, |s, cx| {
                                            s.set_value(String::new(), window, cx)
                                        });
                                    }
                                });
                            }
                            let key = if hidden {
                                "rules.hide_notice_success"
                            } else {
                                "rules.unhide_notice_success"
                            };
                            this.show_success_notice(
                                t_args(locale, key, &[("id", id.as_str())]),
                                cx,
                            );
                        }
                        Err(err) => {
                            let err_s = err.to_string();
                            this.show_error_notice(
                                t_args(
                                    locale,
                                    "rules.notice_save_failed",
                                    &[("error", err_s.as_str())],
                                ),
                                cx,
                            );
                        }
                    }
                    cx.notify();
                });
            },
        )
        .detach();
    }

    pub fn restore_watch_alert(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let locale = Locale::current(cx);
        let Some(global) = YeziGlobal::try_global(cx) else {
            self.show_error_notice(
                t_args(
                    locale,
                    "rules.notice_save_failed",
                    &[("error", "core unavailable")],
                ),
                cx,
            );
            return;
        };
        let core = Arc::clone(&global.core);
        let social = core.social();
        let app_id = app_id.to_owned();
        let requested = app_id.clone();
        let revision = self.app_store.read(cx).watch_snapshot_revision();
        spawn_core(
            cx,
            async move {
                core.blocking(move || {
                    social.restore_watch_notification(&requested)?;
                    let current = social.get_watch_notifications()?.into_iter().find(|row| {
                        canonical_lookup_id(&row.app_id) == canonical_lookup_id(&requested)
                    });
                    Ok((current, social.get_dismissed_watch_notifications().ok()))
                })
                .await
            },
            move |modal, result, cx| {
                let locale = Locale::current(cx);
                match result {
                    Ok((restored, dismissed)) => {
                        if revision != modal.app_store.read(cx).watch_snapshot_revision() {
                            return;
                        }
                        modal.app_store.update(cx, |store, cx| {
                            store.watch_alert_restored(&app_id, restored);
                            if let Some(dismissed) = dismissed {
                                store.library.dismissed_watches = dismissed;
                            }
                            cx.notify();
                        });
                        modal.show_success_notice(
                            t_args(
                                locale,
                                "rules.restore_watch_notice_success",
                                &[("id", &app_id)],
                            ),
                            cx,
                        );
                    }
                    Err(error) => modal.show_error_notice(
                        t_args(
                            locale,
                            "rules.notice_save_failed",
                            &[("error", &error.to_string())],
                        ),
                        cx,
                    ),
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn submit_manual_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_submitting {
            return;
        }
        let locale = Locale::current(cx);
        let target = self
            .selected_installed_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| self.custom_id_input.read(cx).value().trim().to_string());

        if target.trim().is_empty() {
            self.show_error_notice(t(locale, "rules.notice_select_app"), cx);
            return;
        }
        let target_key = canonical_lookup_id(&target);

        match self.rule_type {
            ManualRuleType::Frozen => {
                self.set_rule_frozen_with(&target, true, Some(window.window_handle()), cx);
            }
            ManualRuleType::Hidden => {
                // 隐藏需异步重拉目录：表单在成功回调中再收起，避免失败时输入已被清空
                self.set_rule_hidden_with(&target, true, Some(window.window_handle()), cx);
            }
            ManualRuleType::Skip => {
                let already_frozen = self
                    .app_store
                    .read(cx)
                    .library
                    .update_rules
                    .iter()
                    .any(|r| r.is_frozen && canonical_lookup_id(&r.app_id) == target_key);
                if already_frozen {
                    self.show_error_notice(
                        t_args(
                            locale,
                            "rules.notice_skip_frozen",
                            &[("id", target.as_str())],
                        ),
                        cx,
                    );
                    return;
                }
                let ver = self.skip_version_input.read(cx).value().trim().to_string();
                if ver.is_empty() {
                    self.show_error_notice(t(locale, "rules.notice_input_skip_version"), cx);
                    return;
                }
                self.set_rule_skip_version_with(
                    &target,
                    Some(&ver),
                    Some(window.window_handle()),
                    cx,
                );
            }
        }
    }

    fn reset_add_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_add_open = false;
        self.selected_installed_id = None;
        self.custom_id_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.skip_version_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }
}
