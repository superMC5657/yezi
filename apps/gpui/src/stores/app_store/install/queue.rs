//! 单项、批量更新和合集共用一次安装尝试。只有收到终态回执才推进下一项。
use super::*;
use crate::modals::CollectionPreviewModal;
use crate::stores::DownloadTaskMode;
use gpui::WeakEntity;
use yezi_core::installer::{InstallFailure, InstallRequest};
use yezi_core::models::InstallMode;

#[derive(Default)]
pub(in crate::stores::app_store) struct InstallQueue {
    next_gate_id: u64,
    waiting_gates: std::collections::VecDeque<InstallConfirmRequest>,
    pending: HashMap<u64, (InstallJob, String)>,
    file_updates: HashMap<String, InstallJob>,
    batch: Option<Batch>,
}

struct InstallJob {
    request: InstallRequest,
    directory: Option<PathBuf>,
    in_batch: bool,
}

struct BatchItem {
    name: String,
    request: InstallRequest,
}

struct Batch {
    collection: Option<WeakEntity<CollectionPreviewModal>>,
    remaining: std::vec::IntoIter<BatchItem>,
    success: usize,
    failed: usize,
    skipped: usize,
    pending: usize,
}

enum Outcome {
    NeedsReview,
    Success,
    Failed,
    Skipped,
}

impl Batch {
    fn mounted(&self) -> bool {
        self.collection
            .as_ref()
            .is_none_or(|modal| modal.upgrade().is_some())
    }

    fn record(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::NeedsReview => self.pending += 1,
            Outcome::Success => self.success += 1,
            Outcome::Failed => self.failed += 1,
            Outcome::Skipped => self.skipped += 1,
        }
    }

    fn summary(&self, locale: Locale) -> (String, NoticeTone) {
        let partial = self.failed + self.skipped + self.pending > 0;
        let key = match (self.collection.is_some(), partial) {
            (true, false) => "collection.preview.batch_install_done",
            (true, true) => "collection.preview.batch_install_partial",
            (false, false) => "toast.batch_update_success",
            (false, true) => "toast.batch_update_partial",
        };
        let key = if self.pending > 0 {
            "toast.batch_with_pending"
        } else {
            key
        };
        let success = self.success.to_string();
        let text = t_args(
            locale,
            key,
            &[
                ("count", &success),
                ("success", &success),
                ("failed", &self.failed.to_string()),
                ("skipped", &self.skipped.to_string()),
                ("pending", &self.pending.to_string()),
            ],
        );
        (
            text,
            if partial {
                NoticeTone::Warning
            } else {
                NoticeTone::Success
            },
        )
    }
}

fn installer_available(cx: &App) -> bool {
    #[cfg(test)]
    if cx.has_global::<tests::Recorder>() {
        return true;
    }
    YeziGlobal::try_global(cx).is_some()
}

impl AppStore {
    pub fn install_app_with_options(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        directory: Option<PathBuf>,
        is_update: bool,
        cx: &mut Context<Self>,
    ) {
        let update = is_update
            .then(|| {
                self.library
                    .updates
                    .iter()
                    .find(|u| canonical_lookup_id(&u.app_id) == canonical_lookup_id(app_id))
            })
            .flatten();
        if is_update && self.update_source_revision > 0 && update.is_none() {
            return;
        }
        self.start_individual_install(
            InstallRequest {
                app_id: app_id.into(),
                asset_name,
                quick_install: !is_update,
                mode: install_mode_for_update_flag(is_update),
                expected_version: update
                    .and_then(|u| u.release_target.as_ref().map(|_| u.latest_version.clone())),
                release_target: update.and_then(|u| u.release_target.clone()),
                ..Default::default()
            },
            directory,
            cx,
        );
    }

    pub fn install_detail_asset(
        &mut self,
        app_id: &str,
        asset: Option<String>,
        target: Option<yezi_core::models::SharedReleaseTarget>,
        is_update: bool,
        cx: &mut Context<Self>,
    ) {
        self.start_individual_install(
            InstallRequest {
                app_id: app_id.into(),
                asset_name: asset,
                mode: install_mode_for_update_flag(is_update),
                release_target: target,
                ..Default::default()
            },
            None,
            cx,
        );
    }

    pub(crate) fn start_individual_install(
        &mut self,
        mut request: InstallRequest,
        directory: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(&request.app_id);
        if !installer_available(cx)
            || !self.can_install(&key)
            || self.has_blocking_modal()
            || self.installs.batch.as_ref().is_some_and(|batch| {
                batch
                    .remaining
                    .as_slice()
                    .iter()
                    .any(|item| canonical_lookup_id(&item.request.app_id) == key)
            })
        {
            return;
        }
        request.custom_install_dir = directory
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned());
        self.start_install_job(
            InstallJob {
                request,
                directory,
                in_batch: false,
            },
            cx,
        );
    }

    pub fn update_selected_observed_package(
        &mut self,
        app_id: &str,
        asset: String,
        choice: [u8; 32],
        target: Option<yezi_core::models::SharedReleaseTarget>,
        cx: &mut Context<Self>,
    ) {
        self.start_observed_package_update(
            app_id,
            asset,
            format!("appx-choice:{}", hex::encode(choice)),
            target,
            cx,
        );
    }

    pub(super) fn retry_observed_package_update(
        &mut self,
        task: &crate::stores::DownloadTaskItem,
        cx: &mut Context<Self>,
    ) {
        let (Some(choice), Some(asset), Some(attempt)) = (
            &task.observed_package_choice,
            &task.requested_asset,
            task.attempt_id,
        ) else {
            return;
        };
        let current = self.downloads.get(&task.raw_app_id);
        if task.mode != DownloadTaskMode::Update
            || !current.is_some_and(|live| {
                live.attempt_id == Some(attempt)
                    && live.mode == DownloadTaskMode::Update
                    && live.observed_package_choice.as_ref() == Some(choice)
                    && live.requested_asset.as_ref() == Some(asset)
                    && matches!(
                        live.status,
                        crate::stores::DownloadTaskStatus::Error
                            | crate::stores::DownloadTaskStatus::Cancelled
                    )
                    && !live.is_tampered()
            })
        {
            return;
        }
        self.start_observed_package_update(
            &task.raw_app_id,
            asset.clone(),
            choice.clone(),
            task.release_target.clone(),
            cx,
        );
    }

    fn start_observed_package_update(
        &mut self,
        app_id: &str,
        asset: String,
        choice: String,
        release_target: Option<yezi_core::models::SharedReleaseTarget>,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if !installer_available(cx)
            || !self.can_install(&key)
            || !self.library.is_installed(app_id)
            || self.has_blocking_modal()
            || self.install_batch_busy()
        {
            return;
        }
        self.dispatch_install(
            InstallJob {
                request: InstallRequest {
                    app_id: app_id.into(),
                    asset_name: Some(asset),
                    mode: InstallMode::Update,
                    binding_token: Some(choice),
                    release_target,
                    ..Default::default()
                },
                directory: None,
                in_batch: false,
            },
            None,
            cx,
        );
    }

    pub(super) fn open_repair_dependency_details(
        &mut self,
        raw_id: &str,
        mode: InstallMode,
        asset: Option<String>,
        token: String,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(raw_id);
        if !installer_available(cx)
            || !self.can_install(&key)
            || self.has_blocking_modal()
            || self.install_batch_busy()
            || !self
                .downloads
                .get(&key)
                .and_then(|t| t.package_failure.as_ref())
                .is_some_and(|report| report.repair_details.as_ref() == Some(&token))
        {
            return;
        }
        self.dispatch_install(
            InstallJob {
                request: InstallRequest {
                    app_id: raw_id.into(),
                    release_target: self
                        .downloads
                        .get(&key)
                        .and_then(|t| t.release_target.clone()),
                    asset_name: asset,
                    expected_version: self
                        .downloads
                        .get(&key)
                        .and_then(|t| t.expected_version.clone()),
                    mode,
                    binding_token: Some(token),
                    ..Default::default()
                },
                directory: None,
                in_batch: false,
            },
            None,
            cx,
        );
    }

    pub(super) fn can_install(&self, key: &str) -> bool {
        !key.is_empty()
            && !self.library.installing_app_ids.contains(key)
            && !self.library.uninstalling_app_ids.contains(key)
            && !self.library.pending_actions.contains(key)
            && !self
                .library
                .uninstall_reviews
                .iter()
                .any(|row| row.id == key)
            && !self
                .downloads
                .get(key)
                .is_some_and(|task| task.status.is_active())
    }

    pub fn batch_update_all<'a>(
        &mut self,
        targets: impl IntoIterator<Item = &'a UpdateItem>,
        cx: &mut Context<Self>,
    ) {
        let items = targets
            .into_iter()
            .map(|item| BatchItem {
                name: item.app_name.clone(),
                request: InstallRequest {
                    app_id: item.app_id.clone(),
                    expected_version: Some(item.latest_version.clone()),
                    release_target: item.release_target.clone(),
                    mode: InstallMode::Update,
                    ..Default::default()
                },
            })
            .collect();
        self.start_install_batch(items, None, cx);
    }

    pub(crate) fn install_batch_busy(&self) -> bool {
        self.installs.batch.is_some()
    }

    pub(crate) fn start_collection_batch(
        &mut self,
        targets: Vec<(String, String)>,
        owner: WeakEntity<CollectionPreviewModal>,
        cx: &mut Context<Self>,
    ) -> bool {
        let items = targets
            .into_iter()
            .map(|(app_id, name)| BatchItem {
                name,
                request: InstallRequest {
                    app_id,
                    quick_install: true,
                    mode: InstallMode::Install,
                    ..Default::default()
                },
            })
            .collect();
        self.start_install_batch(items, Some(owner), cx)
    }

    fn start_install_batch(
        &mut self,
        mut targets: Vec<BatchItem>,
        collection: Option<WeakEntity<CollectionPreviewModal>>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.install_batch_busy()
            || self.has_blocking_modal()
            || targets.is_empty()
            || !installer_available(cx)
        {
            return false;
        }
        let mut seen = HashSet::new();
        targets.retain(|item| seen.insert(canonical_lookup_id(&item.request.app_id)));
        self.library.is_updating_all = collection.is_none();
        self.installs.batch = Some(Batch {
            collection,
            remaining: targets.into_iter(),
            success: 0,
            failed: 0,
            skipped: 0,
            pending: 0,
        });
        // 合集按钮的 update 尚未退出，不在同一借用内写回弹窗进度。
        let store = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = store.update(cx, |store, cx| store.advance_install_batch(cx));
        });
        cx.notify();
        true
    }

    fn advance_install_batch(&mut self, cx: &mut Context<Self>) {
        let Some(mut batch) = self.installs.batch.take() else {
            return;
        };
        cx.notify();
        if !batch.mounted() {
            return;
        }
        while let Some(BatchItem { name, request }) = batch.remaining.next() {
            let key = canonical_lookup_id(&request.app_id);
            let obsolete = request.mode == InstallMode::Update
                && self.update_source_revision > 0
                && !self.library.updates.iter().any(|u| {
                    canonical_lookup_id(&u.app_id) == key
                        && request.expected_version.as_ref() == Some(&u.latest_version)
                        && request.release_target == u.release_target
                });
            if obsolete
                || !self.can_install(&key)
                || (batch.collection.is_some() && self.library.is_installed(&request.app_id))
            {
                batch.record(Outcome::Skipped);
                continue;
            }
            if let Some(modal) = &batch.collection {
                let current = batch.success + batch.failed + batch.skipped + batch.pending + 1;
                let total = current + batch.remaining.len();
                let _ = modal.update(cx, |modal, cx| {
                    modal.set_install_progress(Some((current, total, name)), cx);
                });
            }
            self.installs.batch = Some(batch);
            self.start_install_job(
                InstallJob {
                    request,
                    directory: None,
                    in_batch: true,
                },
                cx,
            );
            return;
        }
        if let Some(modal) = &batch.collection {
            let _ = modal.update(cx, |modal, cx| modal.set_install_progress(None, cx));
        } else {
            self.library.is_updating_all = false;
            self.refresh_cached_updates(cx);
        }
        if batch.success > 0 {
            self.refresh_installed_apps(cx);
        }
        let (text, tone) = batch.summary(Locale::current(cx));
        self.emit_toast(text, tone, cx);
    }

    fn start_install_job(&mut self, job: InstallJob, cx: &mut Context<Self>) {
        if job.request.mode != InstallMode::Update {
            return self.dispatch_install(job, None, cx);
        }
        let key = canonical_lookup_id(&job.request.app_id);
        self.library.installing_app_ids.insert(key.clone());
        self.prepare_file_consent(key, Some(job), cx);
    }

    pub(super) fn prepare_uninstall(&mut self, key: String, cx: &mut Context<Self>) {
        if !installer_available(cx) {
            return;
        }
        self.library.uninstalling_app_ids.insert(key.clone());
        self.prepare_file_consent(key, None, cx);
    }

    fn prepare_file_consent(
        &mut self,
        key: String,
        update: Option<InstallJob>,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.library.review_epoch;
        #[cfg(test)]
        if let Some(recorder) = cx.try_global::<tests::Recorder>() {
            return self.receive_file_consent(
                key,
                update,
                epoch,
                recorder
                    .next_consent_error
                    .take()
                    .map_or_else(|| Ok(recorder.next_consent.take()), Err),
                cx,
            );
        }
        let action = if update.is_some() {
            LifecycleAction::BindFile
        } else {
            LifecycleAction::AllowRemoval
        };
        let core = YeziGlobal::global(cx).core.clone();
        let id = key.clone();
        spawn_core(
            cx,
            async move { core.installer().preview_file_consent(&id, action).await },
            move |store, result, cx| store.receive_file_consent(key, update, epoch, result, cx),
        )
        .detach();
        cx.notify();
    }

    fn receive_file_consent(
        &mut self,
        key: String,
        update: Option<InstallJob>,
        epoch: u64,
        result: yezi_core::AppResult<Option<yezi_core::services::ActionPreview>>,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        if update.is_none() {
            self.library.uninstalling_app_ids.remove(&key);
        }
        if self.library.review_epoch != epoch {
            if let (Ok(Some(plan)), Some(global)) = (result, YeziGlobal::try_global(cx)) {
                global.core.installer().revoke_review(plan.token);
            }
            if let Some(job) = update {
                self.abandon_file_update(job);
            }
            return;
        }
        match result {
            Ok(None) => match update {
                Some(job) => self.dispatch_install(job, None, cx),
                None => self.run_uninstall(&key, None, false, cx),
            },
            Ok(Some(plan)) => {
                let name = self.installed_display_name(&key);
                let action = if let Some(job) = update {
                    self.installs.file_updates.insert(plan.token.clone(), job);
                    LifecycleAction::BindFile
                } else {
                    LifecycleAction::AllowRemoval
                };
                self.library
                    .uninstall_reviews
                    .push_back(UninstallReview::new(
                        key,
                        name,
                        ReviewPlan::Action {
                            action,
                            token: plan.token,
                            target: plan.target,
                            detail: plan.detail,
                            continue_after_consent: true,
                        },
                    ));
            }
            Err(error) => {
                let message = yezi_core::services::user_error_detail(&error);
                if let Some(job) = update {
                    self.begin_install_task(&job);
                    self.downloads.mark_command_error(&key, &error);
                    if !job.in_batch && !self.detail_visible(&key) {
                        self.emit_toast(
                            t_args(
                                Locale::current(cx),
                                "toast.update_failed",
                                &[("error", &message)],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                    self.finish_install(job, Outcome::Failed, cx);
                } else {
                    // Match Tauri: show the blocked review dialog with escape hatches
                    // instead of a toast-only dead end when removal consent fails.
                    let name = self.installed_display_name(&key);
                    let mut review = UninstallReview::new(
                        key.clone(),
                        name,
                        ReviewPlan::Removal(UninstallOutcome::NeedsReview { message }),
                    );
                    review.target = self
                        .library
                        .installed_by_key(&key)
                        .map(|app| app.install_path.clone());
                    review.blocked = true;
                    self.library.uninstall_reviews.push_back(review);
                }
            }
        }
    }

    pub(super) fn resolve_file_update(
        &mut self,
        token: &str,
        accepted: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(mut job) = self.installs.file_updates.remove(token) else {
            return;
        };
        if accepted {
            job.request.binding_token = Some(token.to_owned());
            self.dispatch_install(job, None, cx);
        } else {
            self.finish_install(job, Outcome::Skipped, cx);
        }
    }

    fn abandon_file_update(&mut self, job: InstallJob) {
        self.library
            .installing_app_ids
            .remove(&canonical_lookup_id(&job.request.app_id));
        if job.in_batch {
            self.installs.batch = None;
            self.library.is_updating_all = false;
        }
    }

    pub(super) fn discard_file_updates(&mut self) {
        self.installs.waiting_gates.clear();
        self.navigation.modal_stack.retain(|modal| {
            !matches!(
                modal,
                OpenModal::InstallConfirm(InstallConfirmRequest {
                    kind: InstallConfirmKind::UnverifiedAsset { .. },
                    ..
                })
            )
        });
        for (job, _) in std::mem::take(&mut self.installs.pending).into_values() {
            self.abandon_file_update(job);
        }
        for job in std::mem::take(&mut self.installs.file_updates).into_values() {
            self.abandon_file_update(job);
        }
    }

    fn begin_install_task(&mut self, job: &InstallJob) -> u64 {
        let request = &job.request;
        let mode = if request.mode == InstallMode::Update {
            DownloadTaskMode::Update
        } else {
            DownloadTaskMode::Install
        };
        let meta =
            self.resolve_download_meta(&canonical_lookup_id(&request.app_id), &request.app_id);
        let attempt_id = self.downloads.begin_command(
            &request.app_id,
            mode,
            request.asset_name.as_deref(),
            job.directory.clone(),
            request.placement,
            meta,
        );
        self.downloads.remember_install_request(
            &request.app_id,
            attempt_id,
            Some(request),
            request.release_target.clone(),
        );
        attempt_id
    }

    fn dispatch_install(
        &mut self,
        mut job: InstallJob,
        approval: Option<String>,
        cx: &mut Context<Self>,
    ) {
        job.request.allow_unverified = approval.is_some();
        if approval.is_some() {
            // The first attempt already consumed the binding under the installer lock.
            if !job
                .request
                .binding_token
                .as_deref()
                .is_some_and(|t| t.starts_with("appx-choice:"))
            {
                job.request.binding_token = None;
            }
        }
        let key = canonical_lookup_id(&job.request.app_id);
        let attempt_id = self.begin_install_task(&job);
        self.library.installing_app_ids.insert(key);
        cx.notify();

        #[cfg(test)]
        if let Some(recorder) = cx.try_global::<tests::Recorder>() {
            recorder.record(job, approval);
            return;
        }

        let core = Arc::clone(&YeziGlobal::global(cx).core);
        let request = job.request.clone();
        spawn_core(
            cx,
            async move {
                core.installer()
                    .install_app_attempt(request, approval, Some(attempt_id))
                    .await
            },
            move |store, result, cx| store.receive_install(job, result, cx),
        )
        .detach();
    }

    fn receive_install(
        &mut self,
        job: InstallJob,
        result: Result<InstalledApp, InstallFailure>,
        cx: &mut Context<Self>,
    ) {
        let id = &job.request.app_id;
        let is_update = job.request.mode == InstallMode::Update;
        let locale = Locale::current(cx);
        let result = result.map_err(|mut failure| {
            failure.error = self.prefer_visible_integrity_failure(id, failure.error, locale);
            failure
        });
        let outcome = match result {
            Ok(app) => {
                self.downloads.mark_install_succeeded(id);
                self.library.upsert_installed(app);
                if is_update {
                    self.library.remove_updates_for(id);
                    cx.emit(AppEvent::detail_cache_invalidate(id.clone()));
                }
                if !job.in_batch {
                    self.refresh_installed_apps(cx);
                    if is_update {
                        self.refresh_cached_updates(cx);
                    }
                    let key = if is_update {
                        "toast.update_success"
                    } else {
                        "toast.install_success"
                    };
                    let msg = t_args(locale, key, &[("name", &self.installed_display_name(id))]);
                    if !self.detail_visible(id) {
                        self.emit_toast(msg, NoticeTone::Success, cx);
                    }
                }
                Outcome::Success
            }
            Err(InstallFailure {
                error: yezi_core::AppError::UnverifiedChecksum { app_id, asset_name },
                approval: Some(approval),
            }) if !job.request.allow_unverified
                && !approval.is_empty()
                && !asset_name.is_empty()
                && canonical_lookup_id(&app_id) == canonical_lookup_id(id)
                && (!job.in_batch || self.installs.batch.as_ref().is_some_and(Batch::mounted)) =>
            {
                // 展示已解析的包名；重试必须使用原选择器，自动选择不能变成手选。
                self.downloads.remove_task(id);
                self.installs.next_gate_id = self.installs.next_gate_id.wrapping_add(1);
                let gate_id = self.installs.next_gate_id;
                let gate = InstallConfirmRequest {
                    app_id: id.clone(),
                    kind: InstallConfirmKind::UnverifiedAsset {
                        gate_id,
                        asset_name: Some(asset_name),
                        custom_install_dir: job.directory.clone(),
                        is_update,
                    },
                };
                self.installs.pending.insert(gate_id, (job, approval));
                self.installs.waiting_gates.push_back(gate);
                self.show_next_gate(cx);
                return;
            }
            Err(InstallFailure {
                error: yezi_core::AppError::AlreadyCurrent,
                ..
            }) => {
                self.downloads.remove_task(id);
                self.library.remove_updates_for(id);
                self.refresh_installed_apps(cx);
                Outcome::Skipped
            }
            Err(InstallFailure {
                error:
                    error @ (yezi_core::AppError::InstallNeedsVerification
                    | yezi_core::AppError::RestartRequired(_)),
                ..
            }) => {
                let key = if matches!(error, yezi_core::AppError::RestartRequired(_)) {
                    "uninstall_review.restart_required"
                } else {
                    "uninstall_review.install_needs_verification"
                };
                let message = t(locale, key).to_string();
                self.downloads
                    .mark_pending(id, matches!(error, yezi_core::AppError::RestartRequired(_)));
                if let Some(global) = YeziGlobal::try_global(cx) {
                    self.downloads
                        .apply_confirmed_installs(&global.core.installer().downloads_snapshot());
                }
                if !job.in_batch
                    && !self.detail_visible(id)
                    && self
                        .downloads
                        .get(id)
                        .is_some_and(|t| t.status == crate::stores::DownloadTaskStatus::Pending)
                {
                    self.emit_toast(message, NoticeTone::Warning, cx);
                }
                Outcome::NeedsReview
            }
            Err(err) if yezi_core::installer::download::release_changed(&err.error) => {
                if is_update {
                    self.invalidate_updates(Some(id), cx);
                }
                self.downloads.mark_command_error(id, &err.error);
                cx.emit(AppEvent::detail_cache_invalidate(id.clone()));
                if job.in_batch || !self.detail_visible(id) {
                    let message = t(locale, "detail.install.release_changed");
                    self.emit_toast(format!("{id} · {message}"), NoticeTone::Warning, cx);
                }
                Outcome::Skipped
            }
            Err(err) => {
                let message = yezi_core::services::user_error_detail(&err.error);
                if let Some(stage) = yezi_core::services::cancellation_stage(&err.error) {
                    self.finish_cancellation(id, stage, job.in_batch, cx);
                    Outcome::Skipped
                } else if self
                    .downloads
                    .mark_command_error(id, &err.error)
                    .is_user_cancel()
                {
                    Outcome::Skipped
                } else {
                    if !job.in_batch && !self.detail_visible(id) {
                        let key = if is_update {
                            "toast.update_failed"
                        } else {
                            "toast.install_failed"
                        };
                        self.emit_toast(
                            t_args(locale, key, &[("error", &message)]),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                    Outcome::Failed
                }
            }
        };
        self.finish_install(job, outcome, cx);
    }

    pub(in crate::stores::app_store) fn show_next_gate(&mut self, cx: &mut Context<Self>) {
        if self.library.uninstall_reviews.is_empty() && !self.has_blocking_modal() {
            if let Some(gate) = self.installs.waiting_gates.pop_front() {
                self.open_modal(OpenModal::InstallConfirm(gate), cx);
            }
        }
    }

    pub(in crate::stores::app_store) fn resolve_install_gate(
        &mut self,
        gate_id: u64,
        accepted: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((job, approval)) = self.installs.pending.remove(&gate_id) else {
            return;
        };
        if accepted && (!job.in_batch || self.installs.batch.as_ref().is_some_and(Batch::mounted)) {
            self.dispatch_install(job, Some(approval), cx);
        } else {
            self.finish_install(job, Outcome::Skipped, cx);
        }
    }

    fn finish_install(&mut self, job: InstallJob, outcome: Outcome, cx: &mut Context<Self>) {
        self.library
            .installing_app_ids
            .remove(&canonical_lookup_id(&job.request.app_id));
        // Finished runs and external-installer receipts both land in the history.
        self.library.history_revision = self.library.history_revision.wrapping_add(1);
        if job.in_batch {
            if let Some(batch) = &mut self.installs.batch {
                batch.record(outcome);
                self.advance_install_batch(cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
