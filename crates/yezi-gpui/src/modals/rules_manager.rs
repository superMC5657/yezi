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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RulesTab {
    #[default]
    All,
    Skipped,
    Frozen,
    Hidden,
    Watch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ManualRuleType {
    #[default]
    Frozen,
    Hidden,
    Skip,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RulesTabCounts {
    pub all: usize,
    pub skipped: usize,
    pub frozen: usize,
    pub hidden: usize,
    pub watch: usize,
}

#[derive(Debug, Clone)]
pub struct RuleIdentity {
    pub display_name: String,
    pub icon: String,
    pub icon_bg: String,
    pub show_id: bool,
}

pub fn resolve_rule_identity(
    app_id: &str,
    installed_by_id: &HashMap<String, InstalledApp>,
    catalog_by_id: &HashMap<String, AppSummary>,
) -> RuleIdentity {
    let key = canonical_lookup_id(app_id);
    let installed = installed_by_id.get(&key);
    let summary = catalog_by_id.get(&key);

    let display_name = if let Some(inst) = installed {
        resolve_installed_app_name(inst, catalog_by_id)
    } else if let Some(sum) = summary {
        if sum.core.name.trim().is_empty() {
            app_id.to_string()
        } else {
            sum.core.name.clone()
        }
    } else {
        app_id.to_string()
    };

    let (icon, icon_bg) = summary
        .map(|s| (s.core.icon.clone(), s.core.icon_bg.clone()))
        .unwrap_or_default();
    let show_id = installed.is_some() || display_name != app_id;

    RuleIdentity {
        display_name,
        icon,
        icon_bg,
        show_id,
    }
}

/// 规则与关注提醒筛选结果集合。
pub struct FilteredRulesOutput<'a> {
    pub rules: Vec<(&'a UpdateRule, RuleIdentity)>,
    pub watches: Vec<(&'a WatchDismissedEntry, RuleIdentity)>,
    pub counts: RulesTabCounts,
}

/// 纯领域筛选与 Tab 数量计算：保证 `All` 与各分桶计数严格闭合。
pub fn filter_rules_and_watches<'a>(
    rules: &'a [UpdateRule],
    watches: &'a [WatchDismissedEntry],
    tab: RulesTab,
    query: &str,
    installed_by_id: &HashMap<String, InstalledApp>,
    catalog_by_id: &HashMap<String, AppSummary>,
) -> FilteredRulesOutput<'a> {
    let q = query.trim().to_lowercase();
    let matches_q = |app_id: &str, display_name: &str| -> bool {
        q.is_empty()
            || app_id.to_lowercase().contains(&q)
            || display_name.to_lowercase().contains(&q)
    };

    let query_rules: Vec<(&'a UpdateRule, RuleIdentity)> = rules
        .iter()
        .map(|r| {
            let id = resolve_rule_identity(&r.app_id, installed_by_id, catalog_by_id);
            (r, id)
        })
        .filter(|(r, id)| matches_q(&r.app_id, &id.display_name))
        .collect();

    let query_watches: Vec<(&'a WatchDismissedEntry, RuleIdentity)> = watches
        .iter()
        .map(|w| {
            let id = resolve_rule_identity(&w.app_id, installed_by_id, catalog_by_id);
            (w, id)
        })
        .filter(|(w, id)| matches_q(&w.app_id, &id.display_name))
        .collect();

    let counts = RulesTabCounts {
        all: query_rules.len() + query_watches.len(),
        skipped: query_rules
            .iter()
            .filter(|(r, _)| r.skipped_version.is_some())
            .count(),
        frozen: query_rules.iter().filter(|(r, _)| r.is_frozen).count(),
        hidden: query_rules.iter().filter(|(r, _)| r.is_hidden).count(),
        watch: query_watches.len(),
    };

    let filtered_rules = query_rules
        .into_iter()
        .filter(|(r, _)| match tab {
            RulesTab::All => true,
            RulesTab::Skipped => r.skipped_version.is_some(),
            RulesTab::Frozen => r.is_frozen,
            RulesTab::Hidden => r.is_hidden,
            RulesTab::Watch => false,
        })
        .collect();

    let filtered_watches = if matches!(tab, RulesTab::All | RulesTab::Watch) {
        query_watches
    } else {
        Vec::new()
    };

    FilteredRulesOutput {
        rules: filtered_rules,
        watches: filtered_watches,
        counts,
    }
}

fn format_rule_timestamp(ts: i64, locale: Locale) -> String {
    if ts <= 0 {
        return t(locale, "rules.recent_set").to_string();
    }
    let secs = if ts > 100_000_000_000 { ts / 1000 } else { ts };
    let days_total = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let (y, m, d) = civil_from_days(days_total);
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{minute:02}")
}

/// Howard Hinnant civil-from-days 算法（UTC）。
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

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

impl Render for RulesManagerModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let store_snap = self.app_store.read(cx);
        let update_rules = store_snap.library.update_rules.clone();
        let dismissed_watches = store_snap.library.dismissed_watches.clone();
        let installed_apps = store_snap.library.installed_apps.clone();
        let mut installed_by_id: HashMap<String, InstalledApp> = HashMap::new();
        for inst in &installed_apps {
            installed_by_id.insert(canonical_lookup_id(&inst.app_id), inst.clone());
        }
        let mut catalog_by_id: HashMap<String, AppSummary> = HashMap::new();
        // 合并目录（官方 + 本地库）作为身份来源，本地收录/自定义应用同样能解析名称与图标
        for sum in store_snap.full_merged_catalog_apps() {
            catalog_by_id.insert(canonical_lookup_id(&sum.core.id), sum.clone());
        }
        let icon_store = store_snap.icon_store();
        let mut updates_by_id: HashMap<String, UpdateItem> = HashMap::new();
        for upd in &store_snap.library.updates {
            updates_by_id.insert(canonical_lookup_id(&upd.app_id), upd.clone());
        }

        let FilteredRulesOutput {
            rules: filtered_rules,
            watches: filtered_watches,
            counts,
        } = filter_rules_and_watches(
            &update_rules,
            &dismissed_watches,
            self.rules_tab,
            &self.filter_query,
            &installed_by_id,
            &catalog_by_id,
        );
        let total_count = update_rules.len() + dismissed_watches.len();

        // 标题严格不挂角标（数量落在 Tab 上）
        let header = h_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(18.0))
            .pb(px(14.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(YeziIcon::Shield)
                            .size(px(18.0))
                            .text_color(palette.brand_primary),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(t(locale, "rules.title")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("rules-toggle-add-btn")
                            .when(self.is_add_open, |b| {
                                b.secondary()
                                    .icon(Icon::new(YeziIcon::ChevronUp).size(px(13.0)))
                                    .label(SharedString::from(t(locale, "rules.collapse_add")))
                            })
                            .when(!self.is_add_open, |b| {
                                b.primary()
                                    .icon(Icon::new(YeziIcon::Plus).size(px(13.0)))
                                    .label(SharedString::from(t(locale, "rules.add_rule")))
                            })
                            .compact()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.is_add_open = !this.is_add_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("rules-close-btn")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    ),
            )
            .into_any_element();

        let add_panel = if self.is_add_open {
            let inst_count_s = installed_apps.len().to_string();
            let installed_chips: Vec<AnyElement> = installed_apps
                .iter()
                .take(12)
                .enumerate()
                .map(|(ix, inst)| {
                    let active = self.selected_installed_id.as_deref().is_some_and(|s| {
                        canonical_lookup_id(s) == canonical_lookup_id(&inst.app_id)
                    });
                    let aid = inst.app_id.clone();
                    let label = if inst.version.trim().is_empty() {
                        inst.app_name.clone()
                    } else {
                        format!("{} v{}", inst.app_name, strip_version_prefix(&inst.version))
                    };
                    Button::new(("rules-pick-inst", ix))
                        .when(active, |b| b.primary())
                        .when(!active, |b| b.secondary())
                        .xsmall()
                        .compact()
                        .label(SharedString::from(label))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this
                                .selected_installed_id
                                .as_deref()
                                .is_some_and(|s| s == aid)
                            {
                                this.selected_installed_id = None;
                            } else {
                                this.selected_installed_id = Some(aid.clone());
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .collect();

            Some(
                v_flex()
                    .w_full()
                    .px(px(24.0))
                    .py(px(14.0))
                    .gap(px(10.0))
                    .bg(palette.card_bg_subtle)
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(
                                Icon::new(YeziIcon::Plus)
                                    .size(px(14.0))
                                    .text_color(palette.brand_primary),
                            )
                            .child(t(locale, "rules.form_manual_title")),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "rules.form_step_target")),
                            )
                            .when(!installed_chips.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_size(theme.typography.xs)
                                        .text_color(palette.text_tertiary)
                                        .child(t_args(
                                            locale,
                                            "rules.form_select_installed",
                                            &[("count", inst_count_s.as_str())],
                                        )),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .children(installed_chips),
                                )
                            })
                            .when(self.selected_installed_id.is_none(), |col| {
                                col.child(Input::new(&self.custom_id_input).small())
                            }),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "rules.form_step_action")),
                            )
                            .child(SegmentedControl::new(
                                "rules-manual-type",
                                self.rule_type,
                                vec![
                                    SegmentedOption::new(
                                        ManualRuleType::Frozen,
                                        t(locale, "rules.form_type_frozen"),
                                    )
                                    .icon(YeziIcon::Lock),
                                    SegmentedOption::new(
                                        ManualRuleType::Hidden,
                                        t(locale, "rules.form_type_hidden"),
                                    )
                                    .icon(YeziIcon::EyeOff),
                                    SegmentedOption::new(
                                        ManualRuleType::Skip,
                                        t(locale, "rules.form_type_skip"),
                                    )
                                    .icon(YeziIcon::SkipForward),
                                ],
                                cx.listener(|this, val: &ManualRuleType, _, cx| {
                                    this.rule_type = *val;
                                    cx.notify();
                                }),
                            ))
                            .when(self.rule_type == ManualRuleType::Skip, |col| {
                                col.child(
                                    div()
                                        .w(px(260.0))
                                        .child(Input::new(&self.skip_version_input).small()),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("rules-add-cancel")
                                    .secondary()
                                    .small()
                                    .label(SharedString::from(t(locale, "rules.cancel")))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.is_add_open = false;
                                        this.selected_installed_id = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("rules-add-submit")
                                    .primary()
                                    .small()
                                    .label(SharedString::from(if self.is_submitting {
                                        t(locale, "rules.form_saving")
                                    } else {
                                        t(locale, "rules.confirm_add")
                                    }))
                                    .disabled(self.is_submitting)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_manual_rule(window, cx);
                                    })),
                            ),
                    ),
            )
        } else {
            None
        };

        let tabs_bar = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(10.0))
            .gap(px(8.0))
            .flex_wrap()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(palette.border_subtle)
            .child(
                SegmentedControl::new(
                    "rules-tab-filter",
                    self.rules_tab,
                    vec![
                        SegmentedOption::new(RulesTab::All, t(locale, "rules.tab_all_short"))
                            .count(counts.all),
                        SegmentedOption::new(
                            RulesTab::Skipped,
                            t(locale, "rules.tab_skipped_short"),
                        )
                        .icon(YeziIcon::SkipForward)
                        .count(counts.skipped),
                        SegmentedOption::new(RulesTab::Frozen, t(locale, "rules.tab_frozen_short"))
                            .icon(YeziIcon::Lock)
                            .count(counts.frozen),
                        SegmentedOption::new(RulesTab::Hidden, t(locale, "rules.tab_hidden_short"))
                            .icon(YeziIcon::EyeOff)
                            .count(counts.hidden),
                        SegmentedOption::new(RulesTab::Watch, t(locale, "rules.tab_watch_short"))
                            .icon(YeziIcon::Eye)
                            .count(counts.watch),
                    ],
                    cx.listener(|this, val: &RulesTab, _, cx| {
                        this.set_tab(*val, cx);
                    }),
                )
                .size(SegmentedSize::Compact),
            )
            .child(
                div()
                    .w(px(200.0))
                    .child(Input::new(&self.search_input).small()),
            );

        let list_body = if filtered_rules.is_empty() && filtered_watches.is_empty() {
            let mut empty = EmptyState::new().icon(YeziIcon::ShieldAlert).title(t(
                locale,
                if total_count == 0 {
                    "rules.empty_no_rules"
                } else {
                    "rules.empty_filtered"
                },
            ));
            if total_count == 0 && !self.is_add_open {
                empty = empty.action(
                    Button::new("rules-empty-add")
                        .primary()
                        .icon(Icon::new(YeziIcon::Plus).size(px(14.0)))
                        .label(SharedString::from(t(locale, "rules.add_first_rule")))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.is_add_open = true;
                            cx.notify();
                        })),
                );
            }
            empty.into_any_element()
        } else {
            let mut rows: Vec<AnyElement> = Vec::new();
            for (ix, (rule, identity)) in filtered_rules.into_iter().enumerate() {
                let app_id = rule.app_id.clone();
                let pending_update = updates_by_id.get(&canonical_lookup_id(&app_id)).cloned();
                let skip_badge = rule
                    .skipped_version
                    .as_deref()
                    .map(|v| t_args(locale, "rules.badge_skipped", &[("version", v)]));
                let date_str = format_rule_timestamp(rule.updated_at, locale);
                let effective_label =
                    t_args(locale, "rules.effective_at", &[("date", date_str.as_str())]);

                let id_skip = app_id.clone();
                let id_clear_skip = app_id.clone();
                let id_freeze = app_id.clone();
                let next_frozen = !rule.is_frozen;
                let id_hide = app_id.clone();
                let next_hidden = !rule.is_hidden;

                rows.push(
                    h_flex()
                        .id(("rules-row", ix))
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .child({
                            let frame = AppIconFrame::new(identity.display_name.clone())
                                .app_id(app_id.clone())
                                .icon_bg(identity.icon_bg.clone())
                                .remote_url_hint(identity.icon.clone())
                                .size(AppIconFrameSize::Md);
                            match icon_store.clone() {
                                Some(store) => frame.icon_store(store),
                                None => frame,
                            }
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.md)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(identity.display_name),
                                        )
                                        .when(identity.show_id, |r| {
                                            r.child(
                                                div()
                                                    .font_family(theme.mono_font_family.clone())
                                                    .text_size(theme.typography.xs)
                                                    .text_color(palette.text_tertiary)
                                                    .truncate()
                                                    .child(app_id.clone()),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when_some(skip_badge, |r, lbl| {
                                            r.child(StatusTag::new(lbl).tone(NoticeTone::Warning))
                                        })
                                        .when(rule.is_frozen, |r| {
                                            r.child(
                                                StatusTag::new(t(locale, "rules.badge_frozen"))
                                                    .tone(NoticeTone::Info),
                                            )
                                        })
                                        .when(rule.is_hidden, |r| {
                                            r.child(StatusTag::new(t(locale, "rules.badge_hidden")))
                                        })
                                        .child(
                                            div()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(effective_label),
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .flex_shrink_0()
                                .when_some(pending_update, |btns, upd| {
                                    let latest_v = upd.latest_version.clone();
                                    let id_s = id_skip.clone();
                                    btns.child(
                                        Button::new(("rule-skip-btn", ix))
                                            .secondary()
                                            .xsmall()
                                            .label(SharedString::from(t(
                                                locale,
                                                "rules.skip_version",
                                            )))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_rule_skip_version(
                                                    &id_s,
                                                    Some(&latest_v),
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .when(rule.skipped_version.is_some(), |btns| {
                                    let id_s = id_clear_skip.clone();
                                    btns.child(
                                        Button::new(("rule-clear-skip-btn", ix))
                                            .secondary()
                                            .xsmall()
                                            .label(SharedString::from(t(
                                                locale,
                                                "rules.restore_reminder",
                                            )))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_rule_skip_version(&id_s, None, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new(("rule-freeze-btn", ix))
                                        .secondary()
                                        .xsmall()
                                        .label(SharedString::from(t(
                                            locale,
                                            if rule.is_frozen {
                                                "rules.unlock_version"
                                            } else {
                                                "rules.lock_version"
                                            },
                                        )))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_rule_frozen(&id_freeze, next_frozen, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("rule-hide-btn", ix))
                                        .secondary()
                                        .xsmall()
                                        .label(SharedString::from(t(
                                            locale,
                                            if rule.is_hidden {
                                                "rules.unhide_app"
                                            } else {
                                                "rules.hide_app"
                                            },
                                        )))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_rule_hidden(&id_hide, next_hidden, cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                );
            }

            for (wix, (entry, identity)) in filtered_watches.into_iter().enumerate() {
                let app_id = entry.app_id.clone();
                let read_label = t_args(
                    locale,
                    "rules.badge_watch_read",
                    &[("version", entry.version.as_str())],
                );
                let date_str = format_rule_timestamp(entry.dismissed_at, locale);
                let dismissed_label =
                    t_args(locale, "rules.dismissed_at", &[("date", date_str.as_str())]);
                let id_restore = app_id.clone();

                rows.push(
                    h_flex()
                        .id(("rules-watch-row", wix))
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .child({
                            let frame = AppIconFrame::new(identity.display_name.clone())
                                .app_id(app_id.clone())
                                .icon_bg(identity.icon_bg.clone())
                                .remote_url_hint(identity.icon.clone())
                                .size(AppIconFrameSize::Md);
                            match icon_store.clone() {
                                Some(store) => frame.icon_store(store),
                                None => frame,
                            }
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.md)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(identity.display_name),
                                        )
                                        .when(identity.show_id, |r| {
                                            r.child(
                                                div()
                                                    .font_family(theme.mono_font_family.clone())
                                                    .text_size(theme.typography.xs)
                                                    .text_color(palette.text_tertiary)
                                                    .truncate()
                                                    .child(app_id),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(StatusTag::new(read_label).tone(NoticeTone::Info))
                                        .child(
                                            div()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(dismissed_label),
                                        ),
                                ),
                        )
                        .child(
                            Button::new(("rule-restore-watch-btn", wix))
                                .secondary()
                                .xsmall()
                                .label(SharedString::from(t(locale, "rules.restore_reminder")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.restore_watch_alert(&id_restore, cx);
                                })),
                        )
                        .into_any_element(),
                );
            }

            v_flex()
                .w_full()
                .gap(px(8.0))
                .children(rows)
                .into_any_element()
        };

        let body = v_flex()
            .w_full()
            .when_some(add_panel, |col, panel| col.child(panel))
            .child(tabs_bar)
            .child(div().w_full().p(px(20.0)).child(list_body))
            .into_any_element();

        let notice_entry = self.notice.read(cx).feedback().cloned();
        let footer = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .bg(palette.card_bg_subtle)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when_some(notice_entry, |slot, fb| {
                        slot.child(InlineNotice::new(fb.tone, fb.text).size(InlineNoticeSize::Sm))
                    }),
            )
            .child(
                Button::new("rules-done-btn")
                    .primary()
                    .label(SharedString::from(t(locale, "rules.done")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(cx);
                    })),
            )
            .into_any_element();

        ModalShell::new("yezi-rules-manager-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(760.0))
            .max_height(Some(px(640.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_runtime::{build_tokio_runtime, YeziGlobal};
    use crate::modals::init_keybindings;
    use crate::theme;
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

    fn make_rule(app_id: &str, skip: Option<&str>, frozen: bool, hidden: bool) -> UpdateRule {
        UpdateRule {
            app_id: app_id.to_string(),
            skipped_version: skip.map(str::to_string),
            is_frozen: frozen,
            is_hidden: hidden,
            updated_at: 1_700_000_000,
        }
    }

    #[test]
    fn rules_five_tab_filtering_and_counts_close() {
        let rules = vec![
            make_rule("acme/alpha", Some("v1.2.0"), false, false),
            make_rule("acme/beta", None, true, false),
            make_rule("acme/gamma", None, false, true),
            make_rule("acme/both", Some("v2.0.0"), true, true),
        ];
        let watches = vec![WatchDismissedEntry {
            app_id: "acme/watch".to_string(),
            version: "v3.0.0".to_string(),
            dismissed_at: 1_700_000_100,
        }];
        let installed = HashMap::new();
        let catalog = HashMap::new();

        let all =
            filter_rules_and_watches(&rules, &watches, RulesTab::All, "", &installed, &catalog);
        let counts = &all.counts;
        assert_eq!(counts.all, 5);
        assert_eq!(counts.skipped, 2);
        assert_eq!(counts.frozen, 2);
        assert_eq!(counts.hidden, 2);
        assert_eq!(counts.watch, 1);
        assert_eq!(all.rules.len() + all.watches.len(), counts.all);

        let skip = filter_rules_and_watches(
            &rules,
            &watches,
            RulesTab::Skipped,
            "",
            &installed,
            &catalog,
        );
        assert_eq!(skip.rules.len(), counts.skipped);
        assert!(skip.watches.is_empty());

        let frz =
            filter_rules_and_watches(&rules, &watches, RulesTab::Frozen, "", &installed, &catalog);
        assert_eq!(frz.rules.len(), counts.frozen);
        assert!(frz.watches.is_empty());

        let hid =
            filter_rules_and_watches(&rules, &watches, RulesTab::Hidden, "", &installed, &catalog);
        assert_eq!(hid.rules.len(), counts.hidden);
        assert!(hid.watches.is_empty());

        let wat =
            filter_rules_and_watches(&rules, &watches, RulesTab::Watch, "", &installed, &catalog);
        assert!(wat.rules.is_empty());
        assert_eq!(wat.watches.len(), counts.watch);
    }

    #[gpui::test]
    async fn rules_manager_mutations_emit_zero_global_toasts_and_unhide_refreshes_catalog(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let tokio = build_tokio_runtime().unwrap();
        let seed_app = "microsoft/powertoys";
        let core = tokio.block_on(async {
            let rt = CoreRuntime::bootstrap(BootstrapOptions {
                data_dir: Some(dir.path().to_path_buf()),
                log_dir: None,
                tokio: tokio.handle().clone(),
                background_tasks: false,
                init_logger: false,
                register_protocol: false,
            })
            .unwrap();
            // 先保证内置回退目录已水合进 SQLite，再标记隐藏
            let _ = rt.catalog().search_apps("", None, None).await;
            rt.updates().set_app_hidden(seed_app, true).unwrap();
            Arc::new(rt)
        });

        let store = cx.update(|cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
            AppStore::init(cx)
        });
        cx.condition(&store, |s, _| s.is_startup_loaded()).await;

        // 隐藏期间 full_catalog_apps 不应包含该应用
        let initially_present = cx.update(|cx| {
            store
                .read(cx)
                .catalog
                .full_catalog_apps
                .iter()
                .any(|a| canonical_lookup_id(&a.core.id) == seed_app)
        });
        assert!(!initially_present);

        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let m = cx.new(|cx| RulesManagerModal::new(st, window, cx));
                modal_entity = Some(m.clone());
                cx.new(|cx| Root::new(m, window, cx))
            })
            .unwrap()
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let toast_count_before = cx.update(|cx| {
            store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len()
        });

        vcx.update(|_window, cx| {
            modal.update(cx, |m, cx| {
                // 锁定 & 跳过版本仅写页脚 InlineNotice，零全局 Toast
                assert!(m.set_rule_frozen(seed_app, true, cx));
                assert!(m.notice.read(cx).text().is_some());
                assert!(m.set_rule_skip_version(seed_app, Some("v1.0.0"), cx));
                m.set_rule_hidden(seed_app, false, cx);
            });
        });

        cx.condition(&store, |s, _| {
            s.catalog
                .full_catalog_apps
                .iter()
                .any(|a| canonical_lookup_id(&a.core.id) == seed_app)
        })
        .await;

        let toast_count_after = cx.update(|cx| {
            store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len()
        });
        assert_eq!(toast_count_after, toast_count_before);
        let footer_msg = cx.update(|cx| {
            modal
                .read(cx)
                .notice_entity()
                .read(cx)
                .text()
                .map(|s| s.to_string())
        });
        assert!(footer_msg.is_some());
    }
}
