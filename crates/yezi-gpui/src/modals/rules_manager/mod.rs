//! 版本控制规则管理弹窗（`RulesManagerModal`，对标 `main:src/components/RulesManagerModal.tsx`）。
//!
//! 严格遵守：
//! - `docs/count-display.md`：标题不挂数字角标，数量落在 5 个分段 Tab 的 `<CountLabel>` 上；
//! - `docs/notifications.md`：所有规则操作结果仅在弹窗页脚 `<InlineNotice>` 反馈，绝不向右下角写入全局 `Toast`。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppIconFrame, AppIconFrameSize, EmptyState, FeedbackState, InlineNotice, InlineNoticeSize,
    SegmentedControl, SegmentedOption, SegmentedSize, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::ModalShell;
use crate::stores::{AppEvent, AppStore};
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
        let sub_icons = app_store
            .read(cx)
            .icon_store()
            .map(|icon_store| cx.observe(&icon_store, |_, _, cx| cx.notify()));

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
            _subscriptions: [sub_search, sub_store, sub_notice]
                .into_iter()
                .chain(sub_icons)
                .collect(),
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
        if let Some(global) = YeziGlobal::try_global(cx) {
            let core = Arc::clone(&global.core);
            self.app_store.update(cx, |s, cx| {
                if let Ok(rules) = core.updates().get_update_rules() {
                    s.library.update_rules = rules;
                }
                if let Ok(dismissed) = core.social().get_dismissed_watch_notifications() {
                    s.library.dismissed_watches = dismissed;
                }
                cx.notify();
            });
        }
    }

    fn show_success_notice(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice.update(cx, |n, cx| n.show_success(text, cx));
    }

    fn show_error_notice(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice.update(cx, |n, cx| n.show_error(text, cx));
    }

    /// 无全局变量时也禁止写全局 Toast；真实运行经 `core` 持久化并同步 `AppStore`。
    pub fn set_rule_frozen(&mut self, app_id: &str, frozen: bool, cx: &mut Context<Self>) -> bool {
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
            return false;
        };
        let core = Arc::clone(&global.core);
        match core.updates().set_app_frozen(app_id, frozen) {
            Ok(_) => {
                self.app_store.update(cx, |s, cx| {
                    if let Ok(rules) = core.updates().get_update_rules() {
                        s.library.update_rules = rules;
                    }
                    if let Ok(cached) = core.updates().get_cached_updates() {
                        s.library.updates = cached;
                    }
                    cx.notify();
                });
                let key = if frozen {
                    "rules.frozen_notice_success"
                } else {
                    "rules.unlock_notice_success"
                };
                self.show_success_notice(t_args(locale, key, &[("id", app_id)]), cx);
                true
            }
            Err(err) => {
                let err_s = err.to_string();
                self.show_error_notice(
                    t_args(
                        locale,
                        "rules.notice_save_failed",
                        &[("error", err_s.as_str())],
                    ),
                    cx,
                );
                false
            }
        }
    }

    pub fn set_rule_skip_version(
        &mut self,
        app_id: &str,
        version: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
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
            return false;
        };
        let core = Arc::clone(&global.core);
        match core.updates().set_app_skip_version(app_id, version) {
            Ok(_) => {
                self.app_store.update(cx, |s, cx| {
                    if let Ok(rules) = core.updates().get_update_rules() {
                        s.library.update_rules = rules;
                    }
                    if let Ok(cached) = core.updates().get_cached_updates() {
                        s.library.updates = cached;
                    }
                    cx.notify();
                });
                let msg = match version {
                    Some(v) => t_args(
                        locale,
                        "rules.notice_skip_success",
                        &[("id", app_id), ("version", v)],
                    ),
                    None => t_args(locale, "rules.restore_notice_success", &[("id", app_id)]),
                };
                self.show_success_notice(msg, cx);
                true
            }
            Err(err) => {
                let err_s = err.to_string();
                self.show_error_notice(
                    t_args(
                        locale,
                        "rules.notice_save_failed",
                        &[("error", err_s.as_str())],
                    ),
                    cx,
                );
                false
            }
        }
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

        spawn_core(
            cx,
            async move {
                core.updates().set_app_hidden(&id_owned, hidden)?;
                let rules = core.updates().get_update_rules()?;
                let updates = core.updates().get_cached_updates()?;
                let custom = core.custom().list_custom_apps(true)?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((id_owned, rules, updates, custom, catalog))
            },
            move |this, res, cx| {
                this.is_submitting = false;
                let locale = Locale::current(cx);
                match res {
                    Ok((id, rules, updates, custom, catalog)) => {
                        this.app_store.update(cx, |s, cx| {
                            s.library.update_rules = rules;
                            s.library.updates = updates;
                            s.library.set_custom_app_entries(custom.clone());
                            s.catalog.sync_local_library_from_entries(&custom);
                            s.catalog.set_full_catalog_apps(catalog);
                            s.hydrate_missing_installed_platforms(cx);
                            cx.emit(AppEvent::CatalogSynced);
                            cx.notify();
                        });
                        if let Some(wh) = reset_form {
                            this.is_add_open = false;
                            this.selected_installed_id = None;
                            let inputs = [
                                this.custom_id_input.clone(),
                                this.skip_version_input.clone(),
                            ];
                            let _ = wh.update(cx, |_, window, cx| {
                                for input in &inputs {
                                    input
                                        .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                                }
                            });
                        }
                        let key = if hidden {
                            "rules.hide_notice_success"
                        } else {
                            "rules.unhide_notice_success"
                        };
                        this.show_success_notice(t_args(locale, key, &[("id", id.as_str())]), cx);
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
        match core.social().restore_watch_notification(app_id) {
            Ok(_) => {
                self.app_store.update(cx, |s, cx| {
                    if let Ok(dismissed) = core.social().get_dismissed_watch_notifications() {
                        s.library.dismissed_watches = dismissed;
                    }
                    cx.notify();
                });
                self.show_success_notice(
                    t_args(
                        locale,
                        "rules.restore_watch_notice_success",
                        &[("id", app_id)],
                    ),
                    cx,
                );
            }
            Err(err) => {
                let err_s = err.to_string();
                self.show_error_notice(
                    t_args(
                        locale,
                        "rules.notice_save_failed",
                        &[("error", err_s.as_str())],
                    ),
                    cx,
                );
            }
        }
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
                if !self.set_rule_frozen(&target, true, cx) {
                    return;
                }
            }
            ManualRuleType::Hidden => {
                // 隐藏需异步重拉目录：表单在成功回调中再收起，避免失败时输入已被清空
                self.set_rule_hidden_with(&target, true, Some(window.window_handle()), cx);
                return;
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
                if !self.set_rule_skip_version(&target, Some(&ver), cx) {
                    return;
                }
            }
        }

        self.reset_add_form(window, cx);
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
