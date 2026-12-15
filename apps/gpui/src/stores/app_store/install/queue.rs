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
    pending: HashMap<u64, (InstallJob, String)>,
    batch: Option<Batch>,
}

struct InstallJob {
    request: InstallRequest,
    directory: Option<PathBuf>,
    in_batch: bool,
}

struct Batch {
    collection: Option<WeakEntity<CollectionPreviewModal>>,
    remaining: std::vec::IntoIter<(String, String)>,
    success: usize,
    failed: usize,
    skipped: usize,
}

enum Outcome {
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
            Outcome::Success => self.success += 1,
            Outcome::Failed => self.failed += 1,
            Outcome::Skipped => self.skipped += 1,
        }
    }

    fn summary(&self, locale: Locale) -> (String, NoticeTone) {
        let partial = self.failed + self.skipped > 0;
        let key = match (self.collection.is_some(), partial) {
            (true, false) => "collection.preview.batch_install_done",
            (true, true) => "collection.preview.batch_install_partial",
            (false, false) => "toast.batch_update_success",
            (false, true) => "toast.batch_update_partial",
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
        self.install_with_destination(app_id, asset_name, directory, None, is_update, cx);
    }

    pub fn install_with_destination(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        directory: Option<PathBuf>,
        single_file_name: Option<String>,
        is_update: bool,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if !installer_available(cx)
            || !self.can_install(&key)
            || self.has_blocking_modal()
            || self.installs.batch.as_ref().is_some_and(|batch| {
                batch
                    .remaining
                    .as_slice()
                    .iter()
                    .any(|(id, _)| canonical_lookup_id(id) == key)
            })
        {
            return;
        }
        self.dispatch_install(
            InstallJob {
                request: InstallRequest {
                    app_id: app_id.to_string(),
                    asset_name,
                    single_file_name,
                    custom_install_dir: directory
                        .as_deref()
                        .map(|p| p.to_string_lossy().into_owned()),
                    binding_token: None,
                    allow_unverified: false,
                    mode: install_mode_for_update_flag(is_update),
                },
                directory,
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
            && !self
                .downloads
                .get(key)
                .is_some_and(|task| task.status.is_active())
    }

    pub fn batch_update_all(&mut self, targets: Vec<UpdateItem>, cx: &mut Context<Self>) {
        let targets = targets
            .into_iter()
            .map(|item| (item.app_id, item.app_name))
            .collect();
        self.start_install_batch(targets, None, cx);
    }

    pub(crate) fn install_batch_busy(&self) -> bool {
        self.installs.batch.is_some()
    }

    pub(crate) fn start_install_batch(
        &mut self,
        mut targets: Vec<(String, String)>,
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
        targets.retain(|(id, _)| seen.insert(canonical_lookup_id(id)));
        self.library.is_updating_all = collection.is_none();
        self.installs.batch = Some(Batch {
            collection,
            remaining: targets.into_iter(),
            success: 0,
            failed: 0,
            skipped: 0,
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
        while let Some((app_id, name)) = batch.remaining.next() {
            let key = canonical_lookup_id(&app_id);
            if !self.can_install(&key)
                || (batch.collection.is_some() && self.library.is_installed(&app_id))
            {
                batch.record(Outcome::Skipped);
                continue;
            }
            if let Some(modal) = &batch.collection {
                let current = batch.success + batch.failed + batch.skipped + 1;
                let total = current + batch.remaining.len();
                let _ = modal.update(cx, |modal, cx| {
                    modal.set_install_progress(Some((current, total, name)), cx);
                });
            }
            let mode = install_mode_for_update_flag(batch.collection.is_none());
            self.installs.batch = Some(batch);
            self.dispatch_install(
                InstallJob {
                    request: InstallRequest {
                        app_id,
                        mode,
                        ..Default::default()
                    },
                    directory: None,
                    in_batch: true,
                },
                None,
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

    fn dispatch_install(
        &mut self,
        mut job: InstallJob,
        approval: Option<String>,
        cx: &mut Context<Self>,
    ) {
        job.request.allow_unverified = approval.is_some();
        let request = &job.request;
        let key = canonical_lookup_id(&request.app_id);
        let mode = if request.mode == InstallMode::Update {
            DownloadTaskMode::Update
        } else {
            DownloadTaskMode::Install
        };
        let meta = self.resolve_download_meta(&key, &request.app_id);
        let attempt_id = self.downloads.begin_command(
            &request.app_id,
            mode,
            request.asset_name.as_deref(),
            job.directory.clone(),
            request.single_file_name.clone(),
            meta,
        );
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
                    self.emit_toast(msg, NoticeTone::Success, cx);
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
                self.open_modal(OpenModal::InstallConfirm(gate), cx);
                return;
            }
            Err(err) if err.error.is_cancelled() => {
                self.downloads.mark_cancelled(id);
                Outcome::Skipped
            }
            Err(err) => {
                let message = err.error.to_string();
                if self.downloads.mark_error(id, &message).is_user_cancel() {
                    Outcome::Skipped
                } else {
                    if !job.in_batch {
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
