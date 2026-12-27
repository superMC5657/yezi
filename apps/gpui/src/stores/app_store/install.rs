//! 安装与下载编排：安装/更新/仅下载/重试、批量更新、卸载、纳管与版本锁定。

use super::*;
use crate::stores::library_store::{ReviewPlan, UninstallReview};
use yezi_core::services::{
    cancellation_stage, CancellationStage, CleanupReport, DownloadAssetResult, LifecycleAction,
    UninstallOutcome,
};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UninstallStage {
    Preview,
    Confirm,
}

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
        self.download_detail_asset(app_id, asset_name, None, cx);
    }

    pub fn download_detail_asset(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        target: Option<yezi_core::models::SharedReleaseTarget>,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let meta = self.resolve_download_meta(&key, app_id);
        self.start_download_only(app_id, asset_name, meta, target, cx);
    }

    /// 以给定元数据登记仅下载任务并发起核心下载（新建与重试共用）。
    fn start_download_only(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        meta: DownloadTaskMeta,
        target: Option<yezi_core::models::SharedReleaseTarget>,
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
            Default::default(),
            meta,
        );
        self.downloads
            .remember_install_request(app_id, attempt_id, None, target.clone());
        cx.notify();

        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .download_bound(&id_owned, asset_name.as_deref(), Some(attempt_id), target)
                    .await;
                (id_owned, res)
            },
            |this, (raw_id, res), cx| {
                this.receive_download(&raw_id, res, cx);
            },
        )
        .detach();
    }

    pub(crate) fn visible_uninstall_review(&self) -> Option<&UninstallReview> {
        self.library
            .uninstall_reviews
            .front()
            .filter(|_| !self.has_blocking_modal())
    }

    fn detail_visible(&self, id: &str) -> bool {
        if self.visible_uninstall_review().is_some() {
            return false;
        }
        matches!(self.navigation.top_modal(),
            Some(OpenModal::AppDetail { app_id, .. }) if canonical_lookup_id(app_id) == canonical_lookup_id(id))
    }

    fn finish_cancellation(
        &mut self,
        id: &str,
        stage: CancellationStage,
        batch: bool,
        cx: &mut Context<Self>,
    ) {
        let key = crate::stores::DownloadTaskItem::cancellation_key(stage);
        let message = t(Locale::current(cx), key);
        self.downloads.mark_cancelled_at_stage(id, Some(stage));
        if !batch
            && !self.detail_visible(id)
            && !self
                .downloads
                .get(id)
                .is_some_and(|task| task.is_tampered())
        {
            self.emit_toast(message.to_string(), NoticeTone::Info, cx);
        }
    }

    fn prefer_visible_integrity_failure(
        &self,
        id: &str,
        error: yezi_core::AppError,
        locale: Locale,
    ) -> yezi_core::AppError {
        match self.downloads.get(id).filter(|task| task.is_tampered()) {
            Some(task) if !matches!(error, yezi_core::AppError::IntegrityMismatch(_)) => {
                yezi_core::AppError::IntegrityMismatch(
                    task.message
                        .clone()
                        .filter(|m| !m.is_empty())
                        .unwrap_or_else(|| t(locale, "detail.install.tamper_blocked").to_owned()),
                )
            }
            _ => error,
        }
    }

    fn receive_download(
        &mut self,
        id: &str,
        result: yezi_core::AppResult<DownloadAssetResult>,
        cx: &mut Context<Self>,
    ) {
        match result
            .map_err(|error| self.prefer_visible_integrity_failure(id, error, Locale::current(cx)))
        {
            Ok(dl) => {
                self.downloads.mark_completed(id, &dl);
                if !self.detail_visible(id)
                    && self
                        .downloads
                        .get(id)
                        .is_some_and(|t| t.status == crate::stores::DownloadTaskStatus::Completed)
                {
                    self.emit_toast(
                        t(
                            Locale::current(cx),
                            "detail.install.download_complete_saved",
                        )
                        .to_owned(),
                        NoticeTone::Success,
                        cx,
                    );
                }
            }
            Err(err) => {
                if let Some(stage) = cancellation_stage(&err) {
                    self.finish_cancellation(id, stage, false, cx);
                } else {
                    let message = yezi_core::services::user_error_detail(&err);
                    self.downloads.mark_command_error(id, &err);
                    if yezi_core::installer::download::release_changed(&err) {
                        cx.emit(crate::stores::AppEvent::DetailCacheInvalidate {
                            app_id: id.to_owned(),
                        });
                    }
                    if !self.detail_visible(id) {
                        self.emit_toast(
                            t_args(
                                Locale::current(cx),
                                "toast.asset_download_failed",
                                &[("error", &message)],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
            }
        }
        cx.notify();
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
        let session = self.watch_snapshot_revision().0;
        let source = self.update_source_revision;
        spawn_core(
            cx,
            async move {
                let updates = core.updates();
                let check_res = updates.check_inventory_updates(true).await;
                let cached = match &check_res {
                    Ok(report) if report.unconfirmed == 0 => updates.get_cached_updates().ok(),
                    _ => None,
                };
                let rules = updates.get_update_rules().ok();
                (check_res, cached, rules)
            },
            move |this, (check_res, cached_opt, rules_opt), cx| {
                this.library.is_checking_updates = false;
                this.library.update_check_progress = None;
                if session != this.watch_snapshot_revision().0
                    || source != this.update_source_revision
                {
                    this.refresh_cached_updates(cx);
                    cx.notify();
                    return;
                }
                if let Some(rules) = rules_opt {
                    this.library.update_rules = rules;
                }
                let locale = Locale::current(cx);
                match check_res {
                    Ok(fresh) => {
                        if this.apply_update_report(fresh, cached_opt, cx) {
                            cx.notify();
                            return;
                        }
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

    pub(super) fn apply_update_report(
        &mut self,
        report: yezi_core::services::CheckReport<SharedUpdateItem>,
        cached: Option<Vec<SharedUpdateItem>>,
        cx: &mut Context<Self>,
    ) -> bool {
        let incomplete = self.warn_incomplete_check(&report, cx);
        self.updates_revision = self.updates_revision.wrapping_add(1);
        self.library.replace_updates(cached.unwrap_or(report.items));
        incomplete
    }

    /// 单个已装应用执行升级（复用 `InstallConfirm` 无校验资产门禁）。
    pub fn apply_update(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.install_app_with_options(app_id, None, None, true, cx);
    }

    pub fn cancel_download(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let Some(task) = self.downloads.get(app_id) else {
            return;
        };
        if task.status != crate::stores::DownloadTaskStatus::Downloading
            || task.is_tampered()
            || task.is_cancelling
        {
            return;
        }
        let attempt_id = task.attempt_id;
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
        if task.is_tampered() || task.status == crate::stores::DownloadTaskStatus::Pending {
            return;
        }
        if task.observed_package_choice.is_some() {
            self.retry_observed_package_update(&task, cx);
            return;
        }
        let raw_id = task.raw_app_id;
        if let Some(token) = task
            .package_failure
            .as_ref()
            .and_then(|f| f.repair_details.clone())
        {
            let mode = match task.mode {
                crate::stores::DownloadTaskMode::Install => install_mode_for_update_flag(false),
                crate::stores::DownloadTaskMode::Update => install_mode_for_update_flag(true),
                crate::stores::DownloadTaskMode::DownloadOnly => return,
            };
            self.open_repair_dependency_details(&raw_id, mode, task.requested_asset, token, cx);
            return;
        }

        match task.mode {
            crate::stores::DownloadTaskMode::DownloadOnly => {
                let asset_name = task.requested_asset;
                let meta = DownloadTaskMeta {
                    app_name: task.app_name,
                    icon: task.icon,
                    icon_bg: task.icon_bg,
                };
                self.start_download_only(&raw_id, asset_name, meta, task.release_target, cx);
            }
            crate::stores::DownloadTaskMode::Install | crate::stores::DownloadTaskMode::Update => {
                let is_update = task.mode == crate::stores::DownloadTaskMode::Update;
                self.start_individual_install(
                    yezi_core::installer::InstallRequest {
                        app_id: raw_id,
                        quick_install: task.quick_install,
                        asset_name: task.requested_asset,
                        expected_version: task.expected_version,
                        release_target: task.release_target,
                        expected_install_dir: task.expected_install_dir,
                        placement: task.placement,
                        mode: install_mode_for_update_flag(is_update),
                        ..Default::default()
                    },
                    task.custom_install_dir,
                    cx,
                );
            }
        }
    }

    pub fn uninstall_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if !self.can_install(&key) {
            return;
        }
        self.prepare_uninstall(key, cx);
    }

    pub fn change_purge(&mut self, old: &str, purge: bool, cx: &mut Context<Self>) {
        let Some(review) = self.library.uninstall_reviews.front() else {
            return;
        };
        if review.busy
            || review.token() != old
            || !matches!(&review.plan,ReviewPlan::Removal(UninstallOutcome::Confirm{package:Some(_),purge:previous,..}) if *previous!=purge)
        {
            return;
        }
        let id = review.id.clone();
        self.respond_uninstall(false, cx);
        self.run_uninstall(&id, None, purge, cx);
    }

    pub fn close_reviews(&mut self, cx: &mut Context<Self>) {
        self.library.review_epoch = self.library.review_epoch.wrapping_add(1);
        self.library.pending_actions.clear();
        self.discard_file_updates();
        if let Some(global) = YeziGlobal::try_global(cx) {
            for row in &self.library.uninstall_reviews {
                if !row.busy && !row.token().is_empty() {
                    global.core.installer().revoke_review(row.token().into());
                }
            }
        }
        self.library.uninstall_reviews.clear();
        cx.notify();
    }

    pub fn preview_lifecycle(
        &mut self,
        id: String,
        action: LifecycleAction,
        title: String,
        cx: &mut Context<Self>,
    ) {
        self.preview_lifecycle_with(
            id,
            action,
            title,
            |store, error, cx| {
                if let Some(message) = error {
                    store.push_toast_internal(message, NoticeTone::Error, cx);
                }
                true
            },
            cx,
        );
    }

    /// The initiating view may reject a late preview. Only accepted plans enter the queue.
    pub fn preview_lifecycle_with(
        &mut self,
        id: String,
        action: LifecycleAction,
        title: String,
        on_result: impl FnOnce(&mut Self, Option<String>, &mut Context<Self>) -> bool + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return false;
        };
        if self.library.uninstall_reviews.iter().any(|r| r.id == id)
            || !self.library.pending_actions.insert(id.clone())
        {
            return false;
        }
        let epoch = self.library.review_epoch;
        let source = id.clone();
        spawn_core(
            cx,
            async move { core.installer().preview_action(source, action).await },
            move |this, res, cx| {
                let current = this.library.review_epoch == epoch;
                if current {
                    this.library.pending_actions.remove(&id);
                }
                if !current || !on_result(this, res.as_ref().err().map(ToString::to_string), cx) {
                    if let (Ok(preview), Some(global)) = (res, YeziGlobal::try_global(cx)) {
                        global.core.installer().revoke_review(preview.token);
                    }
                } else if let Ok(preview) = res {
                    this.library
                        .uninstall_reviews
                        .push_back(UninstallReview::new(
                            id,
                            title,
                            ReviewPlan::Action {
                                action,
                                continue_after_consent: false,
                                token: preview.token,
                                target: preview.target,
                                detail: preview.detail,
                            },
                        ));
                }
                cx.notify()
            },
        )
        .detach();
        cx.notify();
        true
    }

    pub fn respond_uninstall(&mut self, apply: bool, cx: &mut Context<Self>) {
        let Some(review) = self.library.uninstall_reviews.front_mut() else {
            return;
        };
        if review.busy {
            return;
        }
        let token = review.token().to_owned();
        if apply
            && !review.finished()
            && matches!(
                review.plan,
                ReviewPlan::Action {
                    action: LifecycleAction::BindFile,
                    continue_after_consent: true,
                    ..
                }
            )
        {
            self.library.uninstall_reviews.pop_front();
            self.resolve_file_update(&token, true, cx);
            self.show_next_gate(cx);
            cx.notify();
            return;
        }
        if !apply || review.finished() {
            if !token.is_empty() {
                if let Some(global) = YeziGlobal::try_global(cx) {
                    global.core.installer().revoke_review(token.clone());
                }
            }
            self.library.uninstall_reviews.pop_front();
            self.resolve_file_update(&token, false, cx);
            self.show_next_gate(cx);
            cx.notify();
            return;
        }
        if token.is_empty() {
            // A receipt may need inspection, but it can't authorize retry.
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        match &review.plan {
            ReviewPlan::Removal(UninstallOutcome::Confirm { purge, .. }) => {
                let id = review.id.clone();
                let purge = *purge;
                review.busy = true;
                self.run_uninstall(&id, Some(token), purge, cx);
            }
            ReviewPlan::Removal(UninstallOutcome::Done { candidates, .. })
                if !review.selected.is_empty() =>
            {
                let selected: Vec<_> = review
                    .selected
                    .iter()
                    .copied()
                    .filter(|id| candidates.iter().any(|c| c.id == *id && c.can_clean))
                    .collect();
                if selected.len() != review.selected.len() {
                    return;
                }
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
            ReviewPlan::Action { .. } => {
                review.busy = true;
                spawn_core(
                    cx,
                    async move {
                        let result = core.installer().apply_action(token.clone()).await;
                        (token, result)
                    },
                    |this, (token, result), cx| this.finish_action(&token, result, cx),
                )
                .detach();
            }
            _ => (),
        }
        cx.notify()
    }

    fn finish_action(
        &mut self,
        token: &str,
        result: yezi_core::AppResult<()>,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.library.uninstall_reviews.front_mut() else {
            return;
        };
        let ReviewPlan::Action {
            action,
            continue_after_consent,
            ..
        } = &current.plan
        else {
            return;
        };
        if current.token() != token || !current.busy {
            return;
        }
        cx.notify();
        if let Err(e) = result {
            current.busy = false;
            current.error = Some(e.to_string());
            return;
        }
        let resume = (*continue_after_consent).then_some(*action);
        let id = current.id.clone();
        self.library.uninstall_reviews.pop_front();
        self.show_next_gate(cx);
        match resume {
            Some(LifecycleAction::AllowRemoval) => self.run_uninstall(&id, None, false, cx),
            _ => {
                self.library.history_revision = self.library.history_revision.wrapping_add(1);
                self.push_toast_internal(
                    t(Locale::current(cx), "uninstall_review.applied"),
                    NoticeTone::Success,
                    cx,
                );
                self.refresh_installed_apps(cx);
            }
        }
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
            && matches!(&review.plan,ReviewPlan::Removal(UninstallOutcome::Done{token:current,..}) if current==token)
        {
            review.busy = false;
            self.library.history_revision = self.library.history_revision.wrapping_add(1);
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
        let submitted = token.clone();
        let epoch = self.library.review_epoch;
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .uninstall_reviewed(&id_owned, token, purge)
                    .await;
                (key, app_name, res)
            },
            move |this, (key, name, mut res), cx| {
                if this.library.review_epoch != epoch {
                    if let (
                        Ok(
                            UninstallOutcome::Confirm { token, .. }
                            | UninstallOutcome::Done { token, .. },
                        ),
                        Some(g),
                    ) = (&res, YeziGlobal::try_global(cx))
                    {
                        g.core.installer().revoke_review(token.clone());
                    }
                    if submitted.is_some() {
                        match &mut res {
                            Ok(UninstallOutcome::Done {
                                token,
                                candidates,
                                warning: Some(_),
                                ..
                            }) => {
                                // Keep the completed receipt across window
                                // release, but not its revoked cleanup grant.
                                token.clear();
                                for candidate in candidates {
                                    candidate.can_clean = false;
                                }
                            }
                            Ok(UninstallOutcome::NeedsReview { .. }) => (),
                            _ => {
                                this.library.uninstalling_app_ids.remove(&key);
                                this.library.history_revision =
                                    this.library.history_revision.wrapping_add(1);
                                this.refresh_installed_apps(cx);
                                cx.notify();
                                return;
                            }
                        }
                        this.finish_uninstall(key, name, res, UninstallStage::Confirm, None, cx);
                        cx.notify();
                        return;
                    }
                    this.library.uninstalling_app_ids.remove(&key);
                    cx.notify();
                    return;
                }
                let preview = submitted.is_none();
                let previous_target = if let Some(previous) = submitted {
                    let Some(front) = this.library.uninstall_reviews.front() else {
                        return;
                    };
                    if !front.busy || front.token() != previous {
                        return;
                    }
                    let target = match &front.plan {
                        ReviewPlan::Removal(UninstallOutcome::Confirm { target, .. }) => {
                            Some(target.clone())
                        }
                        _ => front.target.clone(),
                    };
                    this.library.uninstall_reviews.pop_front();
                    target
                } else {
                    None
                };
                let stage = if preview {
                    UninstallStage::Preview
                } else {
                    UninstallStage::Confirm
                };
                this.finish_uninstall(key, name, res, stage, previous_target, cx);
                this.show_next_gate(cx);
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
        stage: UninstallStage,
        submitted_target: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.library.uninstalling_app_ids.remove(&key) {
            return;
        }
        let fallback_target = submitted_target.or_else(|| {
            self.library
                .installed_by_key(&key)
                .map(|app| app.install_path.clone())
        });
        let locale = Locale::current(cx);
        let push_review = |reviews: &mut std::collections::VecDeque<UninstallReview>,
                           review: UninstallReview| {
            if stage == UninstallStage::Confirm {
                reviews.push_front(review);
            } else {
                reviews.push_back(review);
            }
        };
        if let Ok(outcome) = &res {
            let show = match outcome {
                UninstallOutcome::Confirm { .. } | UninstallOutcome::NeedsReview { .. } => true,
                UninstallOutcome::Done {
                    items,
                    candidates,
                    warning,
                    read_only,
                    ..
                } => {
                    !candidates.is_empty()
                        || !items.is_empty()
                        || !read_only.is_empty()
                        || warning.is_some()
                }
                UninstallOutcome::Cancelled => false,
            };
            if show {
                let title = match outcome {
                    UninstallOutcome::Confirm { name, version, .. } => format!("{name} {version}"),
                    _ => name.clone(),
                };
                let mut review =
                    UninstallReview::new(key.clone(), title, ReviewPlan::Removal(outcome.clone()));
                if matches!(outcome, UninstallOutcome::NeedsReview { .. }) {
                    review.target = fallback_target.clone();
                }
                push_review(&mut self.library.uninstall_reviews, review);
            }
        }
        match res {
            Ok(UninstallOutcome::Confirm { .. }) => (),
            Ok(UninstallOutcome::Done { warning, .. }) => {
                // An intervening reinstallation may be byte-for-byte identical. A fresh
                // inventory, not this delayed receipt, owns the visible row.
                self.library.history_revision = self.library.history_revision.wrapping_add(1);
                self.library
                    .uninstall_feedback
                    .push(warning.is_none().then_some(name));
                self.refresh_installed_apps(cx);
            }
            Ok(UninstallOutcome::NeedsReview { .. }) => {
                self.library.history_revision = self.library.history_revision.wrapping_add(1);
                self.library.uninstall_feedback.push(None);
                self.refresh_installed_apps(cx);
            }
            Ok(UninstallOutcome::Cancelled) => {
                self.push_toast_internal(
                    t(locale, "toast.uninstall_cancelled"),
                    NoticeTone::Info,
                    cx,
                );
            }
            Err(err) => {
                // Show why YeZi cannot remove it, next to what the user can do instead.
                let mut review = UninstallReview::new(
                    key.clone(),
                    name,
                    ReviewPlan::Removal(UninstallOutcome::NeedsReview {
                        message: err.to_string(),
                    }),
                );
                review.target = fallback_target;
                review.blocked = stage == UninstallStage::Preview;
                push_review(&mut self.library.uninstall_reviews, review);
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
        let app_id = app_id.to_owned();
        let requested = app_id.clone();
        let core = Arc::clone(&global.core);
        let installer = core.installer();
        self.inventory_mutations_pending += 1;
        self.library.begin_inventory();
        spawn_core(
            cx,
            async move {
                core.blocking(move || installer.unmanage_app(&requested))
                    .await
            },
            move |store, result, cx| {
                store.inventory_mutations_pending -= 1;
                let locale = Locale::current(cx);
                match result {
                    Ok(_) => {
                        store.library.remove_installed_key(&key);
                        store.updates_revision = store.updates_revision.wrapping_add(1);
                        store.library.remove_updates_for(&app_id);
                        store.push_toast_internal(
                            t_args(locale, "toast.unmanage_success", &[("name", &app_name)]),
                            NoticeTone::Success,
                            cx,
                        );
                    }
                    Err(error) => store.push_toast_internal(
                        t_args(
                            locale,
                            "toast.uninstall_failed",
                            &[("error", &error.to_string())],
                        ),
                        NoticeTone::Error,
                        cx,
                    ),
                }
                if store.inventory_mutations_pending == 0
                    && (store.library.check_after_inventory || store.inventory_refresh_deferred)
                {
                    store.refresh_installed_apps(cx);
                }
                cx.notify();
            },
        )
        .detach();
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

    pub(crate) fn persist_rule_change(
        &mut self,
        app_id: String,
        change: impl FnOnce(yezi_core::services::UpdatesFacade, &str) -> yezi_core::AppResult<bool>
            + Send
            + 'static,
        cx: &mut Context<Self>,
    ) -> Option<tokio::sync::oneshot::Receiver<yezi_core::AppResult<bool>>> {
        let global = YeziGlobal::try_global(cx)?;
        let updates = global.core.updates();
        let pending = global.writes.enqueue(
            &global.tokio,
            Arc::clone(&global.core),
            format!("rules:{}", canonical_lookup_id(&app_id)),
            move || change(updates, &app_id),
        );
        self.update_rules_revision = self.update_rules_revision.wrapping_add(1);
        let (ack, result) = tokio::sync::oneshot::channel();
        cx.spawn(async move |this, cx| {
            let result = pending
                .await
                .unwrap_or_else(|error| Err(yezi_core::AppError::new(error.to_string())));
            if result.is_ok() {
                let _ = this.update(cx, |store, cx| {
                    store.refresh_update_rules(cx);
                    store.refresh_updates_after_rule(cx);
                });
            }
            let _ = ack.send(result);
        })
        .detach();
        Some(result)
    }

    pub fn set_app_frozen(
        &mut self,
        app_id: &str,
        is_frozen: bool,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(result) = self.persist_rule_change(
            app_id.to_owned(),
            move |updates, id| updates.set_app_frozen(id, is_frozen),
            cx,
        ) else {
            return;
        };
        if !silent_toast {
            let app_id = app_id.to_owned();
            let key = if is_frozen {
                "toast.rule_locked"
            } else {
                "toast.rule_unlocked"
            };
            self.rule_toast(
                result,
                move |locale| t_args(locale, key, &[("id", &app_id)]),
                cx,
            );
        }
    }

    pub fn set_app_skip_version(
        &mut self,
        app_id: &str,
        version: Option<&str>,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let version = version.map(str::to_owned);
        let requested = version.clone();
        let Some(result) = self.persist_rule_change(
            app_id.to_owned(),
            move |updates, id| updates.set_app_skip_version(id, requested.as_deref()),
            cx,
        ) else {
            return;
        };
        if !silent_toast {
            let app_id = app_id.to_owned();
            self.rule_toast(
                result,
                move |locale| match version {
                    Some(version) => t_args(
                        locale,
                        "toast.skip_version",
                        &[("id", &app_id), ("version", &version)],
                    ),
                    None => t_args(locale, "toast.restore_rules", &[("id", &app_id)]),
                },
                cx,
            );
        }
    }

    fn rule_toast(
        &mut self,
        result: tokio::sync::oneshot::Receiver<yezi_core::AppResult<bool>>,
        success: impl FnOnce(Locale) -> String + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let Ok(result) = result.await else { return };
            let _ = this.update(cx, |store, cx| match result {
                Ok(_) => {
                    store.push_toast_internal(success(Locale::current(cx)), NoticeTone::Success, cx)
                }
                Err(error) => store.push_toast_internal(error.to_string(), NoticeTone::Error, cx),
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod uninstall_tests {
    use super::*;
    #[gpui::test]
    fn uninstall_partial_and_uncertain_receipts_are_kept_and_refresh_history(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                let initial = s.library.history_revision;
                let cases = [
                    (
                        "partial",
                        UninstallOutcome::Done {
                            token: String::new(),
                            items: vec![],
                            candidates: vec![],
                            read_only: vec![],
                            warning: Some("shortcut or history write failed".into()),
                        },
                        "shortcut or history write failed",
                    ),
                    (
                        "unknown",
                        UninstallOutcome::NeedsReview {
                            message: "system outcome is uncertain".into(),
                        },
                        "system outcome is uncertain",
                    ),
                ];
                for (id, result, reason) in cases {
                    s.library.uninstalling_app_ids.insert(id.into());
                    s.finish_uninstall(
                        id.into(),
                        id.into(),
                        Ok(result),
                        UninstallStage::Preview,
                        None,
                        cx,
                    );
                    let front = &s.library.uninstall_reviews[0];
                    assert_eq!(front.id, id);
                    assert_eq!(front.removal_notice(), Some(reason));
                    s.respond_uninstall(true, cx);
                    assert!(s.library.uninstalling_app_ids.is_empty());
                    assert!(!s.library.uninstall_reviews[0].busy);
                    s.respond_uninstall(false, cx);
                    assert!(s.library.uninstall_reviews.is_empty());
                }
                assert_eq!(s.library.history_revision, initial.wrapping_add(2));
            });
        });
    }

    #[gpui::test]
    fn uninstall_feedback_waits_for_the_latest_inventory_and_reports_staleness(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.library.uninstalling_app_ids.insert("a".into());
                s.finish_uninstall(
                    "a".into(),
                    "A".into(),
                    Ok(UninstallOutcome::Done {
                        token: String::new(),
                        items: vec![],
                        candidates: vec![],
                        read_only: vec![],
                        warning: None,
                    }),
                    UninstallStage::Preview,
                    None,
                    cx,
                );
                let toasts = s.toast_store().unwrap();
                assert!(toasts.read(cx).toasts().is_empty());
                let old = s.library.begin_inventory();
                s.library.begin_inventory();
                assert!(s.library.inventory_superseded(old));
                s.finish_uninstall_feedback(false, cx);
                s.finish_uninstall_feedback(true, cx);
                let messages = toasts.read(cx).toasts();
                assert_eq!(messages.len(), 1);
                assert_eq!(messages[0].tone, NoticeTone::Warning);
                assert!(messages[0].text.contains("A was uninstalled"));
            });
        });
    }

    #[gpui::test]
    fn outstanding_uninstalls_keep_their_own_review_and_failures_explain_next_steps(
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
                    Ok(UninstallOutcome::Confirm {
                        app_id: "b".into(),
                        name: "B".into(),
                        version: "1".into(),
                        source: "deb".into(),
                        external_single_file: false,
                        package: Some("foo".into()),
                        uninstaller: None,
                        target: "foo".into(),
                        purge: false,
                        token: "token".into(),
                    }),
                    UninstallStage::Preview,
                    None,
                    cx,
                );
                assert!(s.library.uninstalling_app_ids.contains("a"));
                s.finish_uninstall(
                    "c".into(),
                    "C".into(),
                    Err("denied".into()),
                    UninstallStage::Preview,
                    None,
                    cx,
                );
                // Confirm-stage NeedsReview keeps its target and stays at the front of the queue.
                s.library.uninstalling_app_ids.insert("d".into());
                s.finish_uninstall(
                    "d".into(),
                    "D".into(),
                    Ok(UninstallOutcome::NeedsReview {
                        message: "exit 1603".into(),
                    }),
                    UninstallStage::Confirm,
                    Some("C:\\Apps\\D.exe".into()),
                    cx,
                );
                assert_eq!(
                    s.library.uninstall_reviews.front().map(|r| (
                        r.id.as_str(),
                        r.target.as_deref(),
                        r.blocked
                    )),
                    Some(("d", Some("C:\\Apps\\D.exe"), false))
                );
                s.library.uninstall_reviews.pop_front();
                s.finish_uninstall(
                    "a".into(),
                    "A".into(),
                    Ok(UninstallOutcome::Done {
                        token: "t".into(),
                        items: vec!["data".into()],
                        candidates: vec![],
                        read_only: vec![],
                        warning: None,
                    }),
                    UninstallStage::Preview,
                    None,
                    cx,
                );
                assert!(s.library.uninstalling_app_ids.is_empty());
                assert_eq!(s.library.uninstall_reviews.len(), 3);
                assert_eq!(s.library.uninstall_reviews[0].id, "b");
                s.respond_uninstall(false, cx);
                // A refused preview stays on screen with its reason.
                let refused = &s.library.uninstall_reviews[0];
                assert_eq!(refused.id, "c");
                assert!(refused.blocked);
                assert_eq!(refused.removal_notice(), Some("denied"));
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

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use crate::app_runtime::build_tokio_runtime;
    use yezi_core::runtime::BootstrapOptions;

    #[gpui::test]
    async fn uninstall_review_revoke_on_cancel_and_window_release(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let runtime = build_tokio_runtime().unwrap();
        let mut opts = BootstrapOptions::new(runtime.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.init_logger = false;
        opts.register_protocol = false;
        opts.background_tasks = false;
        let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
        let mut app = crate::stores::tests::make_installed("org/tool", "portable_zip");
        app.install_scope = Some(yezi_core::models::InstallScope::YeziPortable);
        let path = dir.path().join("fixture");
        std::fs::write(&path, b"untouched").unwrap();
        app.install_path = path.display().to_string();
        core.state.db().unwrap().save_installed_app(&app).unwrap();
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            YeziGlobal::init(cx, core.clone(), runtime.clone());
            cx.new(|cx| AppStore::new(cx))
        });
        let mut last = String::new();
        for closing in [false, true] {
            store.update(cx, |s, cx| {
                s.uninstall_app("Org/Tool", cx);
                s.uninstall_app("org/tool", cx);
                assert_eq!(s.library.uninstalling_app_ids.len(), 1);
            });
            cx.condition(&store, |s, _| s.library.uninstalling_app_ids.is_empty())
                .await;
            let ticket=store.update(cx,|s,cx|{
                assert_eq!(s.library.uninstall_reviews.len(),1);
                let review=&s.library.uninstall_reviews[0];
                assert!(review.selected.is_empty());
                assert!(matches!(&review.plan, ReviewPlan::Removal(UninstallOutcome::Confirm{purge:false, target,..}) if target==&app.install_path));
                let token=review.token().to_owned();
                if closing{s.close_reviews(cx);}else{s.respond_uninstall(false,cx);}
                assert!(s.library.uninstall_reviews.is_empty());
                token
            });
            assert_ne!(ticket, last);
            assert!(!core.installer().revoke_review(ticket.clone()));
            assert_eq!(std::fs::read(&path).unwrap(), b"untouched");
            last = ticket;
        }
    }
}
