//! 安装与下载编排：安装/更新/仅下载/重试、批量更新、卸载、纳管与版本锁定。

use super::*;
use crate::stores::library_store::UninstallReview;
use yezi_core::services::{CleanupReport, UninstallOutcome};

/// 根据前端更新语义映射核心层强类型 [`yezi_core::models::InstallMode`]。
pub(crate) fn install_mode_for_update_flag(is_update: bool) -> yezi_core::models::InstallMode {
    if is_update {
        yezi_core::models::InstallMode::Update
    } else {
        yezi_core::models::InstallMode::Install
    }
}

mod queue;
pub(super) use queue::InstallQueue;

impl AppStore {
    pub fn quick_install(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.install_app_with_options(app_id, None, None, false, cx);
    }

    /// 仅下载指定构建资产到本地下载目录（不执行安装），与 `DownloadStore` 双向同步进度。
    pub fn download_asset_only(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let meta = self.resolve_download_meta(&key, app_id);
        self.start_download_only(app_id, asset_name, meta, cx);
    }

    /// 以给定元数据登记仅下载任务并发起核心下载（新建与重试共用）。
    fn start_download_only(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        meta: DownloadTaskMeta,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        if !self.can_install(&canonical_lookup_id(app_id)) {
            return;
        }
        let attempt_id = self.downloads.begin_command(
            app_id,
            crate::stores::DownloadTaskMode::DownloadOnly,
            asset_name.as_deref(),
            None,
            meta,
        );
        cx.notify();

        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .download_asset_attempt(&id_owned, asset_name.as_deref(), Some(attempt_id))
                    .await;
                (id_owned, res)
            },
            |this, (raw_id, res), cx| {
                match res {
                    Ok(dl) => {
                        this.downloads.mark_completed(&raw_id, &dl);
                    }
                    Err(err) if err.is_cancelled() => this.downloads.mark_cancelled(&raw_id),
                    Err(err) => {
                        this.downloads.mark_error(&raw_id, err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 启动已纳管应用，失败时弹出 Toast。
    pub fn launch_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move { core.installer().launch_app(&id_owned).await },
            |this, res, cx| {
                if let Err(err) = res {
                    let locale = Locale::current(cx);
                    let msg = t_args(
                        locale,
                        "toast.launch_failed",
                        &[("error", err.to_string().as_str())],
                    );
                    this.push_toast_internal(msg, NoticeTone::Error, cx);
                }
            },
        )
        .detach();
    }

    // ── 我的应用：更新检查、下载取消、卸载/纳管、版本探测与规则变更 ─────────────────

    fn installed_display_name(&self, app_id: &str) -> String {
        let key = canonical_lookup_id(app_id);
        self.catalog
            .merged_by_key(&key)
            .map(|a| a.core.name.clone())
            .or_else(|| {
                self.library
                    .installed_by_key(&key)
                    .map(|i| i.app_name.clone())
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| app_id.to_string())
    }

    /// 先发布零网络盘点，再用同一份本地视图检查更新。
    pub fn check_for_updates_and_refresh(&mut self, cx: &mut Context<Self>) {
        if self.library.is_checking_updates {
            return;
        }
        if YeziGlobal::try_global(cx).is_none() {
            return;
        }
        self.library.is_checking_updates = true;
        self.library.update_check_progress = Some(yezi_core::events::UpdateCheckProgress {
            checked: 0,
            total: 0,
            app_id: String::new(),
            app_name: String::new(),
        });
        cx.notify();

        self.refresh_inventory(true, cx);
    }

    pub(super) fn check_inventory_updates(
        &mut self,
        core: Arc<CoreRuntime>,
        cx: &mut Context<Self>,
    ) {
        spawn_core(
            cx,
            async move {
                let updates = core.updates();
                let check_res = updates.check_inventory_updates(true).await;
                let cached = updates.get_cached_updates().ok();
                let rules = updates.get_update_rules().ok();
                (check_res, cached, rules)
            },
            |this, (check_res, cached_opt, rules_opt), cx| {
                this.library.is_checking_updates = false;
                this.library.update_check_progress = None;
                if let Some(rules) = rules_opt {
                    this.library.update_rules = rules;
                }
                let locale = Locale::current(cx);
                match check_res {
                    Ok(fresh) => {
                        this.library.replace_updates(cached_opt.unwrap_or(fresh));
                        let visible_count = this.sidebar_updates_count();
                        if visible_count == 0 {
                            this.push_toast_internal(
                                t(locale, "toast.all_latest"),
                                NoticeTone::Success,
                                cx,
                            );
                        } else {
                            let count_str = visible_count.to_string();
                            this.push_toast_internal(
                                t_args(locale, "toast.updates_found", &[("count", &count_str)]),
                                NoticeTone::Info,
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.check_failed",
                                &[("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 单个已装应用执行升级（复用 `InstallConfirm` 无校验资产门禁）。
    pub fn apply_update(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.install_app_with_options(app_id, None, None, true, cx);
    }

    pub fn cancel_download(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let attempt_id = self.downloads.get(app_id).and_then(|task| task.attempt_id);
        match global
            .core
            .installer()
            .cancel_download_attempt(app_id, attempt_id)
        {
            Ok(accepted) => self.downloads.set_cancelling(app_id, accepted),
            Err(err) => self.push_toast_internal(err.to_string(), NoticeTone::Error, cx),
        }
        cx.notify();
    }

    pub fn dismiss_download_task(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.downloads.dismiss_task(app_id);
        cx.notify();
    }

    pub fn clear_finished_downloads(&mut self, cx: &mut Context<Self>) {
        self.downloads.clear_finished();
        cx.notify();
    }

    pub fn retry_download_task(
        &mut self,
        task: crate::stores::DownloadTaskItem,
        cx: &mut Context<Self>,
    ) {
        if YeziGlobal::try_global(cx).is_none() {
            return;
        }
        let raw_id = task.raw_app_id;
        match task.mode {
            crate::stores::DownloadTaskMode::DownloadOnly => {
                let asset_name = task.requested_asset;
                let meta = DownloadTaskMeta {
                    app_name: task.app_name,
                    icon: task.icon,
                    icon_bg: task.icon_bg,
                };
                self.start_download_only(&raw_id, asset_name, meta, cx);
            }
            crate::stores::DownloadTaskMode::Install | crate::stores::DownloadTaskMode::Update => {
                let is_update = task.mode == crate::stores::DownloadTaskMode::Update;
                self.install_app_with_options(
                    &raw_id,
                    task.requested_asset,
                    task.custom_install_dir,
                    is_update,
                    cx,
                );
            }
        }
    }

    pub fn uninstall_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.run_uninstall(app_id, None, false, cx);
    }

    pub fn respond_uninstall(&mut self, apply: bool, cx: &mut Context<Self>) {
        let Some(review) = self.library.uninstall_reviews.front_mut() else {
            return;
        };
        if review.busy {
            return;
        }
        if !apply || review.report.is_some() {
            self.library.uninstall_reviews.pop_front();
            cx.notify();
            return;
        }
        match &review.outcome {
            UninstallOutcome::ConfirmDeb { token, .. } => {
                let args = (
                    review.id.clone(),
                    token.clone(),
                    review.selected.contains(&0),
                );
                self.library.uninstall_reviews.pop_front();
                self.run_uninstall(&args.0, Some(args.1), args.2, cx);
            }
            UninstallOutcome::Done { token, .. } if !review.selected.is_empty() => {
                let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
                    return;
                };
                let token = token.clone();
                let selected = review.selected.iter().copied().collect();
                review.busy = true;
                spawn_core(
                    cx,
                    async move {
                        let result = core
                            .installer()
                            .clean_leftovers(token.clone(), selected)
                            .await;
                        (token, result)
                    },
                    |this, (token, result), cx| this.finish_cleanup(&token, result, cx),
                )
                .detach();
            }
            _ => (),
        }
        cx.notify()
    }

    fn finish_cleanup(
        &mut self,
        token: &str,
        result: yezi_core::AppResult<CleanupReport>,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.library.uninstall_reviews.front_mut() else {
            return;
        };
        if review.busy
            && matches!(&review.outcome,UninstallOutcome::Done{token:current,..} if current==token)
        {
            review.busy = false;
            review.report = Some(result.unwrap_or_else(|error| CleanupReport {
                failed: vec![error.to_string()],
                ..Default::default()
            }));
            cx.notify()
        }
    }

    fn run_uninstall(
        &mut self,
        app_id: &str,
        token: Option<String>,
        purge: bool,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() || self.library.uninstalling_app_ids.contains(&key) {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        self.library.uninstalling_app_ids.insert(key.clone());
        cx.notify();
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .uninstall_reviewed(&id_owned, token, purge)
                    .await;
                (key, app_name, res)
            },
            |this, (key, name, res), cx| {
                this.finish_uninstall(key, name, res, cx);
                cx.notify();
            },
        )
        .detach();
    }

    fn finish_uninstall(
        &mut self,
        key: String,
        name: String,
        res: yezi_core::AppResult<UninstallOutcome>,
        cx: &mut Context<Self>,
    ) {
        self.library.uninstalling_app_ids.remove(&key);
        let locale = Locale::current(cx);
        if let Ok(outcome) = &res {
            let show = match outcome {
                UninstallOutcome::ConfirmDeb { .. } => true,
                UninstallOutcome::Done {
                    items,
                    warning,
                    read_only,
                    ..
                } => !items.is_empty() || !read_only.is_empty() || warning.is_some(),
                UninstallOutcome::Cancelled => false,
            };
            if show {
                self.library.uninstall_reviews.push_back(UninstallReview {
                    id: key.clone(),
                    name: name.clone(),
                    outcome: outcome.clone(),
                    selected: Default::default(),
                    busy: false,
                    report: None,
                });
            }
        }
        match res {
            Ok(UninstallOutcome::ConfirmDeb { .. }) => (),
            Ok(UninstallOutcome::Done { .. }) => {
                self.library.remove_installed_key(&key);
                self.library.remove_updates_for(&key);
                self.push_toast_internal(
                    t_args(
                        locale,
                        "toast.uninstall_success",
                        &[("name", name.as_str())],
                    ),
                    NoticeTone::Success,
                    cx,
                );
            }
            Ok(UninstallOutcome::Cancelled) => {
                self.push_toast_internal(
                    t(locale, "toast.uninstall_cancelled"),
                    NoticeTone::Info,
                    cx,
                );
            }
            Err(err) => {
                self.push_toast_internal(
                    t_args(
                        locale,
                        "toast.uninstall_failed",
                        &[("error", err.to_string().as_str())],
                    ),
                    NoticeTone::Error,
                    cx,
                );
            }
        }
    }

    pub fn unmanage_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let locale = Locale::current(cx);
        match global.core.installer().unmanage_app(app_id) {
            Ok(_) => {
                self.library.remove_installed_key(&key);
                self.library.remove_updates_for(app_id);
                self.push_toast_internal(
                    t_args(
                        locale,
                        "toast.unmanage_success",
                        &[("name", app_name.as_str())],
                    ),
                    NoticeTone::Success,
                    cx,
                );
                cx.notify();
            }
            Err(err) => {
                self.push_toast_internal(
                    t_args(
                        locale,
                        "toast.uninstall_failed",
                        &[("error", err.to_string().as_str())],
                    ),
                    NoticeTone::Error,
                    cx,
                );
            }
        }
    }

    pub fn probe_app_version(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = core.installer().probe_app_version(&id_owned).await;
                (app_name, res)
            },
            |this, (name, res), cx| {
                let locale = Locale::current(cx);
                match res {
                    Ok(ver) => {
                        this.refresh_installed_apps(cx);
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.probe_version_success",
                                &[("name", name.as_str()), ("version", ver.as_str())],
                            ),
                            NoticeTone::Success,
                            cx,
                        );
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.probe_version_failed",
                                &[("name", name.as_str()), ("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn set_app_version(&mut self, app_id: &str, version: &str, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let id_owned = app_id.to_string();
        let ver_owned = version.to_string();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .set_app_version(&id_owned, &ver_owned)
                    .await;
                (app_name, res)
            },
            |this, (name, res), cx| {
                let locale = Locale::current(cx);
                match res {
                    Ok(saved) => {
                        this.refresh_installed_apps(cx);
                        let msg = if saved.trim().is_empty() {
                            t_args(
                                locale,
                                "toast.clear_version_success",
                                &[("name", name.as_str())],
                            )
                        } else {
                            t_args(
                                locale,
                                "toast.set_version_success",
                                &[("name", name.as_str()), ("version", saved.as_str())],
                            )
                        };
                        this.push_toast_internal(msg, NoticeTone::Success, cx);
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.set_version_failed",
                                &[("name", name.as_str()), ("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn set_app_frozen(
        &mut self,
        app_id: &str,
        is_frozen: bool,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let locale = Locale::current(cx);
        match global.core.updates().set_app_frozen(app_id, is_frozen) {
            Ok(_) => {
                if let Ok(rules) = global.core.updates().get_update_rules() {
                    self.library.update_rules = rules;
                }
                if let Ok(cached) = global.core.updates().get_cached_updates() {
                    self.library.replace_updates(cached);
                }
                if !silent_toast {
                    let key = if is_frozen {
                        "toast.rule_locked"
                    } else {
                        "toast.rule_unlocked"
                    };
                    self.push_toast_internal(
                        t_args(locale, key, &[("id", app_id)]),
                        NoticeTone::Success,
                        cx,
                    );
                }
                cx.notify();
            }
            Err(err) => {
                if !silent_toast {
                    self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                }
            }
        }
    }

    pub fn set_app_skip_version(
        &mut self,
        app_id: &str,
        version: Option<&str>,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let locale = Locale::current(cx);
        match global.core.updates().set_app_skip_version(app_id, version) {
            Ok(_) => {
                if let Ok(rules) = global.core.updates().get_update_rules() {
                    self.library.update_rules = rules;
                }
                if let Ok(cached) = global.core.updates().get_cached_updates() {
                    self.library.replace_updates(cached);
                }
                if !silent_toast {
                    let msg = match version {
                        Some(v) => t_args(
                            locale,
                            "toast.skip_version",
                            &[("id", app_id), ("version", v)],
                        ),
                        None => t_args(locale, "toast.restore_rules", &[("id", app_id)]),
                    };
                    self.push_toast_internal(msg, NoticeTone::Success, cx);
                }
                cx.notify();
            }
            Err(err) => {
                if !silent_toast {
                    self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                }
            }
        }
    }
}

#[cfg(test)]
mod uninstall_tests {
    use super::*;
    #[gpui::test]
    fn outstanding_uninstalls_keep_their_own_review_and_failures_do_not_enqueue(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                for id in ["a", "b", "c"] {
                    s.library.uninstalling_app_ids.insert(id.into());
                }
                s.finish_uninstall(
                    "b".into(),
                    "B".into(),
                    Ok(UninstallOutcome::ConfirmDeb {
                        package: "foo".into(),
                        token: "token".into(),
                    }),
                    cx,
                );
                assert!(s.library.uninstalling_app_ids.contains("a"));
                s.finish_uninstall("c".into(), "C".into(), Err("denied".into()), cx);
                s.finish_uninstall(
                    "a".into(),
                    "A".into(),
                    Ok(UninstallOutcome::Done {
                        token: "t".into(),
                        items: vec!["data".into()],
                        read_only: vec![],
                        warning: None,
                    }),
                    cx,
                );
                assert!(s.library.uninstalling_app_ids.is_empty());
                assert_eq!(s.library.uninstall_reviews.len(), 2);
                assert_eq!(s.library.uninstall_reviews[0].id, "b");
                s.respond_uninstall(false, cx);
                assert_eq!(s.library.uninstall_reviews[0].id, "a");
                assert!(s.library.uninstall_reviews[0].selected.is_empty());
                s.respond_uninstall(true, cx);
                assert!(!s.library.uninstall_reviews[0].busy);
                s.library.uninstall_reviews[0].busy = true;
                s.respond_uninstall(false, cx);
                s.finish_cleanup("old", Ok(CleanupReport::default()), cx);
                assert!(s.library.uninstall_reviews[0].busy);
                s.finish_cleanup("t", Err("denied".into()), cx);
                let review = &s.library.uninstall_reviews[0];
                assert!(!review.busy);
                assert!(review.report.as_ref().unwrap().failed[0].contains("denied"));
                s.finish_cleanup("t", Ok(CleanupReport::default()), cx);
                assert_eq!(
                    s.library.uninstall_reviews[0]
                        .report
                        .as_ref()
                        .unwrap()
                        .failed
                        .len(),
                    1
                );
            });
        });
    }
}
