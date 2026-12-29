//! 只替换发往安装器的异步边界，逐次投递合成回执。真实按钮入口和门禁回调共用生产状态。
use super::*;
use crate::stores::tests::{make_installed, make_summary, make_test_core, make_update};
use crate::stores::DownloadTaskStatus;
use gpui::{IntoElement, Render, TestAppContext, Window};
use std::cell::RefCell;
use yezi_core::models::InstallPlacement;
use yezi_core::AppError;

#[derive(Default)]
pub(super) struct Recorder {
    attempt: RefCell<Option<(InstallJob, Option<String>)>>,
    pub(super) next_consent_error: RefCell<Option<AppError>>,
    pub(super) next_consent: RefCell<Option<yezi_core::services::ActionPreview>>,
}
impl Global for Recorder {}

impl AppStore {
    pub(crate) fn show_fixture_install_gate(&mut self, cx: &mut Context<Self>) {
        Self::capture_install_attempts(cx);
        self.install_app_with_options("acme/tool", Some("tool.zip".into()), None, false, cx);
        let job = Recorder::take(cx, "acme/tool", InstallMode::Install, None);
        deny(self, job, "fixture", cx);
    }

    pub(crate) fn capture_install_attempts(cx: &mut App) {
        cx.set_global(Recorder::default());
    }
}

impl AppStore {
    pub(crate) fn fail_observed_fixture_attempt(&mut self, message: &str, cx: &mut Context<Self>) {
        let (job, approval) = cx
            .global::<Recorder>()
            .attempt
            .take()
            .expect("one observed attempt");
        assert!(approval.is_none());
        assert!(job
            .request
            .binding_token
            .as_deref()
            .is_some_and(|t| t.starts_with("appx-choice:")));
        self.receive_install(job, Err(AppError::new(message).into()), cx);
    }

    pub(crate) fn captured_observed_selection(cx: &App) -> Option<(String, String)> {
        let recorder = cx.global::<Recorder>();
        let recorded = recorder.attempt.borrow();
        let (job, _) = recorded.as_ref()?;
        assert_eq!(job.request.mode, InstallMode::Update);
        Some((
            job.request.asset_name.clone()?,
            job.request.binding_token.clone()?,
        ))
    }
}

impl Recorder {
    pub(super) fn record(&self, job: InstallJob, approval: Option<String>) {
        assert!(
            self.attempt.replace(Some((job, approval))).is_none(),
            "overlapping attempts"
        );
    }

    fn take(cx: &App, id: &str, mode: InstallMode, approval: Option<&str>) -> InstallJob {
        let (job, actual) = cx.global::<Recorder>().attempt.take().expect("one attempt");
        assert_eq!(job.request.app_id, id);
        assert_eq!(job.request.mode, mode);
        assert_eq!(job.request.allow_unverified, approval.is_some());
        assert_eq!(actual.as_deref(), approval);
        if job.in_batch {
            assert!(job.request.asset_name.is_none());
            assert!(job.request.custom_install_dir.is_none());
        }
        job
    }

    fn idle(cx: &App) {
        assert!(cx.global::<Recorder>().attempt.borrow().is_none());
    }
}

fn setup(cx: &mut TestAppContext) -> Entity<AppStore> {
    cx.update(|cx| {
        Locale::init(cx, Locale::EnUs);
        AppStore::capture_install_attempts(cx);
        cx.new(|cx| AppStore::new(cx))
    })
}

fn preview(store: &Entity<AppStore>, ids: &[&str], cx: &mut App) -> Entity<CollectionPreviewModal> {
    let modal = cx.new(|cx| CollectionPreviewModal::new(store.clone(), None, None, vec![], cx));
    modal.update(cx, |m, cx| {
        m.apply_hydrated_items(ids.iter().map(|id| make_summary(id, &[])).collect(), cx)
    });
    modal
}

fn deny(
    s: &mut AppStore,
    job: InstallJob,
    token: &str,
    cx: &mut Context<AppStore>,
) -> InstallConfirmRequest {
    let id = job.request.app_id.clone();
    let asset = job
        .request
        .asset_name
        .as_deref()
        .unwrap_or("auto.zip")
        .to_string();
    let failure = InstallFailure {
        error: AppError::unverified_checksum(&id, &asset),
        approval: Some(token.into()),
    };
    s.receive_install(job, Err(failure), cx);
    Recorder::idle(cx);
    let Some(OpenModal::InstallConfirm(gate)) = s.navigation.top_modal() else {
        panic!("missing gate")
    };
    assert_eq!(gate.app_id, id);
    assert!(
        matches!(&gate.kind, InstallConfirmKind::UnverifiedAsset { asset_name: Some(name), .. } if name == &asset)
    );
    gate.clone()
}

fn summary(s: &AppStore, cx: &App, tone: NoticeTone, expected: &str) {
    let toasts = s.toast_store().unwrap();
    let messages = toasts.read(cx).toasts();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].tone, tone);
    assert_eq!(messages[0].text.as_ref(), expected);
}

fn busy(s: &AppStore, cx: &App) {
    assert!(s.install_batch_busy());
    assert!(s.toast_store().unwrap().read(cx).toasts().is_empty());
}

#[gpui::test]
fn deb_dependency_details_retry_sends_only_the_current_read_only_choice(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, core) = make_test_core(dir.path());
    let store = setup(cx);
    cx.update(|cx| YeziGlobal::init(cx, core, runtime));
    let id = "acme/editor";
    let choice = format!("deb-repair-details:{}", "ab".repeat(32));
    store.update(cx, |s, cx| {
        s.install_app_with_options(id, Some("editor.deb".into()), None, false, cx);
        let job = Recorder::take(cx, id, InstallMode::Install, None);
        s.receive_install(
            job,
            Err(AppError::DebRepairDetails {
                message: "Missing dependency".into(),
                choice: choice.clone(),
            }
            .into()),
            cx,
        );
        let offer = s.downloads.get(id).unwrap().clone();
        assert_eq!(
            offer
                .package_failure
                .as_ref()
                .unwrap()
                .repair_details
                .as_deref(),
            Some(choice.as_str())
        );
        assert!(!s.library.is_installed(id));
        Recorder::idle(cx);
        s.retry_download_task(offer.clone(), cx);
        let recheck = Recorder::take(cx, id, InstallMode::Install, None);
        assert_eq!(
            recheck.request.binding_token.as_deref(),
            Some(choice.as_str())
        );
        assert_eq!(recheck.request.asset_name.as_deref(), Some("editor.deb"));
        s.receive_install(
            recheck,
            Err(AppError::new("Requested details only; no transaction").into()),
            cx,
        );
        s.retry_download_task(offer, cx);
        Recorder::idle(cx);
        let latest = s.downloads.get(id).unwrap().clone();
        s.retry_download_task(latest, cx);
        let ordinary = Recorder::take(cx, id, InstallMode::Install, None);
        assert!(ordinary.request.binding_token.is_none());
        assert_eq!(ordinary.request.asset_name.as_deref(), Some("editor.deb"));
        assert!(!s.library.is_installed(id));
    });
}

#[gpui::test]
fn partial_deb_shows_missing_package_and_only_retries_original_selector_on_click(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (runtime, core) = make_test_core(dir.path());
    let store = setup(cx);
    let id = "acme/review-ide";
    let asset = "review-ide_2.0_all.deb";
    let blocked = "软件包已部分安装，尚未完成配置。缺少依赖：repair-addon。";
    cx.update(|cx| YeziGlobal::init(cx, core, runtime));
    store.update(cx, |s, cx| {
        s.install_app_with_options(id, Some(asset.into()), None, false, cx);
        let job = Recorder::take(cx, id, InstallMode::Install, None);
        s.receive_install(job, Err(AppError::new(blocked).into()), cx);
        Recorder::idle(cx);
        assert!(!s.library.is_installed(id));
        let failed = s.downloads.get(id).unwrap().clone();
        assert_eq!(failed.status, DownloadTaskStatus::Error);
        assert_eq!(failed.message.as_deref(), Some(blocked));
        s.retry_download_task(failed, cx);
        let retry = Recorder::take(cx, id, InstallMode::Install, None);
        assert_eq!(retry.request.asset_name.as_deref(), Some(asset));
        let blocked = format!("{blocked}本次未启动安装器。");
        s.receive_install(retry, Err(AppError::new(&blocked).into()), cx);
        assert_eq!(
            s.downloads.get(id).unwrap().message.as_deref(),
            Some(blocked.as_str())
        );
        assert!(!s.library.is_installed(id));
        Recorder::idle(cx);
    });
}

#[gpui::test]
fn only_background_install_failures_need_a_toast(cx: &mut TestAppContext) {
    let store = setup(cx);
    let id = "acme/tool";
    store.update(cx, |s, cx| {
        s.replace_or_open_app_detail("ACME/Tool".into(), false, cx);
        s.quick_install(id, cx);
        let job = Recorder::take(cx, id, InstallMode::Install, None);
        s.receive_install(job, Err(AppError::new("setup failed").into()), cx);
        assert_eq!(
            s.downloads.get(id).unwrap().message.as_deref(),
            Some("setup failed")
        );
        assert!(s.toast_store().unwrap().read(cx).toasts().is_empty());
        s.quick_install(id, cx);
        let job = Recorder::take(cx, id, InstallMode::Install, None);
        s.replace_or_open_app_detail("acme/other".into(), false, cx);
        s.receive_install(job, Err(AppError::new("late failure").into()), cx);
        let toasts = s.toast_store().unwrap().read(cx).toasts();
        assert_eq!(toasts.len(), 1);
        assert!(toasts[0].text.contains("late failure"));
    });
}

#[gpui::test]
fn cancellation_toast_follows_focus_for_download_authorization_and_installer_stages(
    cx: &mut TestAppContext,
) {
    run_visibility_matrix(cx, MatrixReceipt::Cancelled);
}

#[gpui::test]
fn noncancelled_receipts_follow_actual_visible_detail_and_do_not_repeat(cx: &mut TestAppContext) {
    run_visibility_matrix(cx, MatrixReceipt::Succeeded);
    run_visibility_matrix(cx, MatrixReceipt::Failed);
}

#[derive(Clone, Copy)]
enum MatrixReceipt {
    Cancelled,
    Succeeded,
    Failed,
}

fn run_visibility_matrix(cx: &mut TestAppContext, receipt: MatrixReceipt) {
    use crate::stores::library_store::{ReviewPlan, UninstallReview};
    for (mode, stage, notice) in [
        (
            DownloadTaskMode::DownloadOnly,
            CancellationStage::Download,
            "toast.download_cancelled",
        ),
        (
            DownloadTaskMode::Install,
            CancellationStage::Authorization,
            "toast.authorization_cancelled",
        ),
        (
            DownloadTaskMode::Update,
            CancellationStage::Installer,
            "toast.install_cancelled",
        ),
    ] {
        for placement in ["inline", "covered", "closed", "other"] {
            // AppStore normally reuses the app-wide ToastStore. Give each
            // independent row of the matrix its own queue and ID sequence.
            cx.update(|cx| {
                use crate::components::ToastStore;
                let toasts = cx.new(|_| ToastStore::new());
                ToastStore::install_global(cx, toasts);
            });
            let store = setup(cx);
            store.update(cx, |s, cx| {
                let id = "acme/tool";
                let job = match mode {
                    DownloadTaskMode::DownloadOnly => {
                        s.downloads
                            .begin_command(id, mode, None, None, Default::default(), Default::default());
                        None
                    }
                    _ => {
                        let mode = if mode == DownloadTaskMode::Update {
                            InstallMode::Update
                        } else {
                            InstallMode::Install
                        };
                        s.install_app_with_options(id, None, None, mode == InstallMode::Update, cx);
                        Some(Recorder::take(cx, id, mode, None))
                    }
                };
                s.replace_or_open_app_detail(id.into(), false, cx);
                match placement {
                    "covered" => s.library.uninstall_reviews.push_back(UninstallReview::new(
                        "another/app".into(),
                        "Another".into(),
                        ReviewPlan::Removal(yezi_core::services::UninstallOutcome::NeedsReview {
                            message: "inspect".into(),
                        }),
                    )),
                    "closed" => {
                        s.close_top_modal(cx);
                    }
                    "other" => s.replace_or_open_app_detail("acme/other".into(), false, cx),
                    _ => {}
                }
                let toast_store = s.toast_store().unwrap();
                assert!(
                    toast_store.read(cx).toasts().is_empty(),
                    "{mode:?} {placement}"
                );
                assert_eq!(
                    s.detail_visible(id),
                    placement == "inline",
                    "{mode:?} {placement}"
                );
                let error = match receipt {
                    MatrixReceipt::Succeeded => None,
                    MatrixReceipt::Failed => Some(AppError::PackageCommand {
                        tool: "dpkg".into(),
                        exit_code: Some(2),
                        diagnostic: "vendor missing dependency (1602)\ninstall-approval:private-receipt-only".into(),
                    }),
                    MatrixReceipt::Cancelled => Some(match stage {
                        CancellationStage::Download => {
                            AppError::cancelled("download-cancelled: stopped")
                        }
                        CancellationStage::Authorization => AppError::AuthorizationCancelled,
                        CancellationStage::Installer => AppError::cancelled("installer closed"),
                    }),
                };
                if let Some(job) = job {
                    s.receive_install(
                        job,
                        error.map_or_else(|| Ok(make_installed(id, "zip")), |e| Err(e.into())),
                        cx,
                    );
                } else {
                    s.receive_download(
                        id,
                        error.map_or_else(
                            || {
                                Ok(DownloadAssetResult {
                        source_token:None,
                                    file_path: "/cache/tool".into(),
                                    file_name: "tool".into(),
                                    dir: "/cache".into(),
                                    sha256: "a".repeat(64),
                                    verified: true,
                                })
                            },
                            Err,
                        ),
                        cx,
                    );
                }
                let task = s.downloads.get(id).unwrap();
                match receipt {
                    MatrixReceipt::Cancelled => {
                        assert_eq!(task.status, DownloadTaskStatus::Cancelled, "{placement}");
                        assert_eq!(task.cancellation_stage, Some(stage), "{placement}");
                    }
                    MatrixReceipt::Succeeded => {
                        assert_eq!(task.status, DownloadTaskStatus::Completed)
                    }
                    MatrixReceipt::Failed => {
                        assert_eq!(task.status, DownloadTaskStatus::Error);
                        let report=task.package_failure.as_ref().unwrap();
                        use yezi_core::services::InstallerOperation;
                        assert_eq!(report.operation, match mode {
                            DownloadTaskMode::Install => InstallerOperation::Install,
                            DownloadTaskMode::Update => InstallerOperation::Update,
                            DownloadTaskMode::DownloadOnly => InstallerOperation::Download,
                        });
                        assert!(!report.diagnostic.contains("private-receipt-only"));
                        assert!(!report.message.contains("private-receipt-only"));
                        assert!(!task.message.as_deref().unwrap().contains("private-receipt-only"));
                        assert_eq!(
                            task.message
                                .as_deref()
                                .unwrap()
                                .matches("vendor missing dependency")
                                .count(),
                            1
                        );
                    }
                }
                let expected_id = (placement != "inline").then_some(1);
                let queued_id = |cx: &gpui::App| toast_store.read(cx).current().map(|item| item.id);
                assert_eq!(queued_id(cx), expected_id, "{mode:?} {placement}");
                if placement != "inline" {
                    let messages = toast_store.read(cx).toasts();
                    assert_eq!(messages.len(), 1);
                    match receipt {
                        MatrixReceipt::Cancelled => {
                            summary(s, cx, NoticeTone::Info, t(Locale::EnUs, notice))
                        }
                        MatrixReceipt::Succeeded => {
                            assert_eq!(messages[0].tone, NoticeTone::Success)
                        }
                        MatrixReceipt::Failed => {
                            assert_eq!(messages[0].tone, NoticeTone::Error);
                            let prefix=match mode {
                                DownloadTaskMode::Install => "Install failed",
                                DownloadTaskMode::Update => "Upgrade failed",
                                DownloadTaskMode::DownloadOnly => "Download failed",
                            };
                            assert_eq!(messages[0].text.matches(prefix).count(),1,"{}",messages[0].text);
                            assert!(!messages[0].text.contains("private-receipt-only"));
                            assert_eq!(
                                messages[0]
                                    .text
                                    .matches("vendor missing dependency")
                                    .count(),
                                1
                            );
                        }
                    }
                }
                // Deduplication can hide a repeated show() at a fixed length,
                // but it cannot hide the new ID it allocates.
                if placement == "covered" {
                    s.respond_uninstall(false, cx);
                }
                s.close_top_modal(cx);
                s.replace_or_open_app_detail(id.into(), false, cx);
                assert!(s.detail_visible(id), "{mode:?} {placement}");
                assert_eq!(
                    queued_id(cx),
                    expected_id,
                    "{mode:?} {placement}: reopening generated feedback"
                );
            });
        }
    }
}

#[gpui::test]
fn authorization_and_background_download_use_the_visible_modal(cx: &mut TestAppContext) {
    let store = setup(cx);
    let id = "acme/tool";
    store.update(cx, |s, cx| {
        s.replace_or_open_app_detail("ACME/Tool".into(), false, cx);
        s.quick_install(id, cx);
        let job = Recorder::take(cx, id, InstallMode::Install, None);
        s.receive_install(job, Err(AppError::AuthorizationCancelled.into()), cx);
        let task = s.downloads.get(id).unwrap();
        assert_eq!(task.status, DownloadTaskStatus::Cancelled);
        assert!(task.message.is_none());
        assert_eq!(
            task.cancellation_stage,
            Some(CancellationStage::Authorization)
        );
        let key =
            crate::stores::DownloadTaskItem::cancellation_key(task.cancellation_stage.unwrap());
        assert_ne!(t(Locale::EnUs, key), t(Locale::ZhCn, key));
        for visible in [true, false] {
            if !visible {
                s.replace_or_open_app_detail("other/tool".into(), false, cx);
            }
            s.downloads.begin_command(
                id,
                crate::stores::DownloadTaskMode::DownloadOnly,
                None,
                None,
                Default::default(),
                Default::default(),
            );
            s.receive_download(id, Err(AppError::new("connection lost")), cx);
            assert_eq!(
                s.downloads.get(id).unwrap().status,
                DownloadTaskStatus::Error
            );
            let messages = s.toast_store().unwrap().read(cx).toasts();
            if visible {
                assert!(messages.is_empty());
            } else {
                assert_eq!(messages.len(), 1);
                assert!(messages[0].text.contains("connection lost"));
            }
        }
    });
}

#[gpui::test]
fn header_timeout_feedback_in_both_command_paths_yields_to_a_fresh_download(
    cx: &mut TestAppContext,
) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        for (id, install) in [("acme/tool", true), ("acme/other", false)] {
            let reason = "等待响应头超时";
            if install {
                s.quick_install(id, cx);
                let job = Recorder::take(cx, id, InstallMode::Install, None);
                s.receive_install(job, Err(AppError::new(reason).into()), cx);
            } else {
                s.downloads.begin_command(
                    id,
                    DownloadTaskMode::DownloadOnly,
                    None,
                    None,
                    Default::default(),
                    Default::default(),
                );
                s.receive_download(id, Err(AppError::new(reason)), cx);
            }
            let failed = s.downloads.get(id).unwrap();
            assert_eq!(failed.status, DownloadTaskStatus::Error);
            assert_eq!(failed.message.as_deref(), Some(reason));
            assert!(s
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .iter()
                .any(|toast| toast.text.contains(reason)));
            let old_attempt = failed.attempt_id;
            s.downloads.begin_command(
                id,
                DownloadTaskMode::DownloadOnly,
                None,
                None,
                Default::default(),
                Default::default(),
            );
            s.receive_download(
                id,
                Ok(DownloadAssetResult {
                    source_token: None,
                    file_path: "/cache/tool".into(),
                    file_name: "tool".into(),
                    dir: "/cache".into(),
                    sha256: "a".repeat(64),
                    verified: true,
                }),
                cx,
            );
            let fresh = s.downloads.get(id).unwrap();
            assert_ne!(fresh.attempt_id, old_attempt);
            assert_eq!(fresh.status, DownloadTaskStatus::Completed);
            assert_eq!(fresh.verified, Some(true));
            assert!(fresh.message.is_none());
        }
    });
}

#[gpui::test]
fn integrity_failure_beats_late_cancel_and_ordinary_error_at_the_real_callback(
    cx: &mut TestAppContext,
) {
    use yezi_core::models::{DownloadProgressPayload, DownloadState};
    let store = setup(cx);
    store.update(cx, |s, cx| {
        for (id, install) in [("acme/tool", true), ("acme/other", false)] {
            let job = if install {
                let target = serde_json::from_value(serde_json::json!({
                    "app_id": id, "repo":"other/builds","id":"R1","tag":"v2",
                    "default_asset":"tool.exe","assets":{"tool.exe":"asset1"}
                }))
                .unwrap();
                s.install_detail_asset(id, None, Some(target), false, cx);
                let job = Recorder::take(cx, id, InstallMode::Install, None);
                assert_eq!(
                    job.request.release_target.as_ref().unwrap().repo,
                    "other/builds"
                );
                Some(job)
            } else {
                s.downloads.begin_command(
                    id,
                    DownloadTaskMode::DownloadOnly,
                    None,
                    None,
                    Default::default(),
                    Default::default(),
                );
                None
            };
            let app = make_summary(id, &["linux"]);
            let attempt_id = s.downloads.get(id).unwrap().attempt_id;
            let message = "checksum differs – vendor /a1602b";
            let frame = DownloadProgressPayload {
                attempt_id,
                task_id: id.to_owned(),
                downloaded_bytes: 100,
                total_bytes: 100,
                speed_bytes_per_sec: 0,
                state: DownloadState::Tampered,
                message: Some(message.to_owned()),
                file_name: None,
            };
            s.downloads.set_cancelling(id, true);
            s.downloads.apply_progress(&frame, Default::default());
            assert!(s
                .app_card_state(&app)
                .install_status
                .download_progress_pct
                .is_none());
            if let Some(job) = job {
                s.receive_install(job, Err(AppError::AuthorizationCancelled.into()), cx);
            } else {
                s.receive_download(id, Err(AppError::new("late connection closed")), cx);
            }
            s.downloads.apply_progress(&frame, Default::default());
            let receipt = s.downloads.get(id).unwrap();
            assert_eq!(receipt.status, DownloadTaskStatus::Error);
            assert_eq!(receipt.message.as_deref(), Some(message));
            assert!(receipt.is_tampered());
            let status = s.app_card_state(&app).install_status;
            assert!(status.download_progress_pct.is_none() && !status.is_installing);
        }
        let toasts = s.toast_store().unwrap().read(cx).toasts();
        assert_eq!(toasts.len(), 2);
        assert!(toasts
            .iter()
            .all(|msg| msg.tone == NoticeTone::Error && msg.text.contains("checksum differs")));
    });
}

#[gpui::test]
fn package_error_in_real_queue_retains_diagnostics_without_nested_operation_summary(
    cx: &mut TestAppContext,
) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        let id = "acme/tool";
        s.quick_install(id, cx);
        let job = Recorder::take(cx, id, InstallMode::Install, None);
        s.receive_install(
            job,
            Err(AppError::PackageCommand {
                tool: "dpkg".into(),
                exit_code: Some(127),
                diagnostic: "vendor 1602; missing dependency\ninstall-approval:test-private".into(),
            }
            .into()),
            cx,
        );
        let task = s.downloads.get(id).unwrap();
        assert_eq!(task.status, DownloadTaskStatus::Error);
        let report = task.package_failure.as_ref().unwrap();
        assert_eq!(
            report.operation,
            yezi_core::services::InstallerOperation::Install
        );
        assert_eq!(report.exit_code, Some(127));
        assert_eq!(report.reason_code, "authorization_or_start");
        assert!(task.cancellation_stage.is_none());
        assert!(report.diagnostic.contains("1602") && !report.message.contains("test-private"));
        let toasts = s.toast_store().unwrap().read(cx).toasts();
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].text.matches("Install failed").count(), 1);
        assert!(!toasts[0].text.contains("test-private"));
    });
}

#[gpui::test]
fn separate_review_layer_keeps_the_covered_detail_failure_visible(cx: &mut TestAppContext) {
    use crate::stores::library_store::{ReviewPlan, UninstallReview};
    let store = setup(cx);
    let id = "acme/tool";
    store.update(cx, |s, cx| {
        s.replace_or_open_app_detail(id.into(), false, cx);
        s.library.uninstall_reviews.push_back(UninstallReview::new(
            "another/app".into(),
            "Another".into(),
            ReviewPlan::Removal(yezi_core::services::UninstallOutcome::NeedsReview {
                message: "inspect".into(),
            }),
        ));
        assert!(s.visible_uninstall_review().is_some());
        s.downloads.begin_command(
            id,
            crate::stores::DownloadTaskMode::DownloadOnly,
            None,
            None,
            Default::default(),
            Default::default(),
        );
        s.receive_download(id, Err(AppError::new("covered failure")), cx);
        assert_eq!(
            s.downloads.get(id).unwrap().status,
            DownloadTaskStatus::Error
        );
        let toasts = s.toast_store().unwrap().read(cx).toasts();
        assert_eq!(toasts.len(), 1);
        assert!(toasts[0].text.contains("covered failure"));
    });
}

#[gpui::test]
fn single_cancel_before_registration_is_delivered_to_the_attempt_and_waits_for_receipt(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let store = setup(cx);
    let id = "acme/tool";
    cx.update(|cx| {
        YeziGlobal::init(cx, core.clone(), tokio.clone());
        store.update(cx, |s, cx| {
            s.quick_install(id, cx);
            let job = Recorder::take(cx, id, InstallMode::Install, None);
            let attempt = s.downloads.get(id).unwrap().attempt_id;
            s.cancel_download(id, cx);
            assert!(s.downloads.get(id).unwrap().is_cancelling);
            let (guard, rx) = tokio.block_on(yezi_core::installer::with_download_attempt(
                attempt,
                async { core.state.downloads.register(id) },
            ));
            assert!(*rx.borrow(), "registration must receive the first click");
            assert!(s.downloads.get(id).unwrap().is_cancelling);
            assert!(!s.library.is_installed(id));
            drop(guard);
            s.receive_install(job, Err(AppError::cancelled("cancelled").into()), cx);
            assert_eq!(
                s.downloads.get(id).unwrap().status,
                DownloadTaskStatus::Cancelled
            );
            assert!(!s.library.is_installed(id));
        });
    });
}

#[gpui::test]
fn batch_updates_wait_for_exact_retry_then_cancel_only_b(cx: &mut TestAppContext) {
    let store = setup(cx);
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            let mut targets = ["Acme/A", "acme/b", "acme/c"].map(make_update).to_vec();
            targets[0].latest_version = "v3.1".into();
            targets[0].release_target = Some(
                yezi_core::models::ReleaseTarget {
                    default_asset: None,
                    candidates: None,
                    digests: Default::default(),
                    app_id: "acme/a".into(),
                    repo: "other/builds".into(),
                    id: "r1".into(),
                    tag: "v3.1".into(),
                    assets: None,
                }
                .into(),
            );
            s.batch_update_all(&targets, cx);
            s.batch_update_all(&targets, cx);
            busy(s, cx);
        })
    });
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            let first = Recorder::take(cx, "Acme/A", InstallMode::Update, None);
            assert_eq!(first.request.expected_version.as_deref(), Some("v3.1"));
            let original = first.request.release_target.clone().unwrap();
            let gate_a = deny(s, first, "lease-a", cx);
            busy(s, cx);
            assert!(s.library.is_updating_all);
            assert!(s.downloads.get("acme/b").is_none());
            s.confirm_install_from_gate(&gate_a, cx);
            s.confirm_install_from_gate(&gate_a, cx);
            let retry = Recorder::take(cx, "Acme/A", InstallMode::Update, Some("lease-a"));
            assert_eq!(retry.request.expected_version.as_deref(), Some("v3.1"));
            assert!(std::sync::Arc::ptr_eq(
                retry.request.release_target.as_ref().unwrap(),
                &original
            ));
            assert_eq!(
                retry.request.release_target.as_ref().unwrap().repo,
                "other/builds"
            );
            busy(s, cx);
            assert!(s.downloads.get("acme/b").is_none());
            s.receive_install(retry, Ok(make_installed("acme/a", "zip")), cx);
            let second = Recorder::take(cx, "acme/b", InstallMode::Update, None);
            assert_eq!(second.request.expected_version.as_deref(), Some("v2.0.0"));
            let gate_b = deny(s, second, "lease-b", cx);
            s.confirm_install_from_gate(&gate_a, cx);
            Recorder::idle(cx);
            assert_eq!(
                s.navigation.top_modal(),
                Some(&OpenModal::InstallConfirm(gate_b.clone()))
            );
            s.cancel_install_confirm(&gate_b, cx);
            assert!(s.downloads.get("acme/b").is_none());
            busy(s, cx);
            let third = Recorder::take(cx, "acme/c", InstallMode::Update, None);
            assert!(s.library.is_updating_all);
            s.receive_install(third, Ok(make_installed("acme/c", "zip")), cx);
            Recorder::idle(cx);
            assert!(!s.library.is_updating_all);
            assert!(!s.install_batch_busy());
            assert!(s.library.installing_app_ids.is_empty());
            assert_eq!(
                s.downloads.get("acme/a").unwrap().status,
                DownloadTaskStatus::Completed
            );
            summary(
                s,
                cx,
                NoticeTone::Warning,
                "Batch update: 2 succeeded · 0 failed · 1 skipped or cancelled",
            );
        })
    });
}

#[gpui::test]
fn explicit_portable_asset_uses_managed_location_through_approval(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        s.install_app_with_options("acme/tool", Some("tool.zip".into()), None, false, cx);
        let first = Recorder::take(cx, "acme/tool", InstallMode::Install, None);
        let gate = deny(s, first, "managed", cx);
        s.confirm_install_from_gate(&gate, cx);
        let retry = Recorder::take(cx, "acme/tool", InstallMode::Install, Some("managed"));
        assert_eq!(retry.request.asset_name.as_deref(), Some("tool.zip"));
        assert!(retry.request.custom_install_dir.is_none());
        assert_eq!(retry.request.placement, InstallPlacement::Portable);
    });
}

#[gpui::test]
fn same_named_gate_is_not_replayable_and_preserves_explicit_options(cx: &mut TestAppContext) {
    let store = setup(cx);
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            let start = |s: &mut AppStore, cx: &mut Context<AppStore>| {
                s.install_app_with_options(
                    "acme/tool",
                    Some("tool.zip".into()),
                    Some("custom/dir".into()),
                    false,
                    cx,
                );
                Recorder::take(cx, "acme/tool", InstallMode::Install, None)
            };
            let first = start(s, cx);
            let old = deny(s, first, "old", cx);
            s.cancel_install_confirm(&old, cx);
            let second = start(s, cx);
            let new = deny(s, second, "new", cx);
            s.confirm_install_from_gate(&old, cx);
            s.cancel_install_confirm(&old, cx);
            Recorder::idle(cx);
            s.confirm_install_from_gate(&new, cx);
            let retry = Recorder::take(cx, "acme/tool", InstallMode::Install, Some("new"));
            assert_eq!(retry.request.asset_name.as_deref(), Some("tool.zip"));
            assert_eq!(
                retry.request.custom_install_dir.as_deref(),
                Some("custom/dir")
            );
            assert_eq!(retry.directory, Some(PathBuf::from("custom/dir")));
            let stale = InstallFailure {
                error: AppError::unverified_checksum("acme/tool", "changed.zip"),
                approval: Some("different".into()),
            };
            s.receive_install(retry, Err(stale), cx);
            Recorder::idle(cx);
            assert!(!s.has_blocking_modal());
            assert_eq!(
                s.downloads.get("acme/tool").unwrap().status,
                DownloadTaskStatus::Error
            );
        })
    });
}

#[gpui::test]
fn collection_waits_for_receipts_and_excludes_installed_and_duplicate_rows(
    cx: &mut TestAppContext,
) {
    let store = setup(cx);
    let modal = cx.update(|cx| {
        store.update(cx, |s, _| {
            s.library
                .set_installed_apps(vec![make_installed("acme/old", "zip")])
        });
        let modal = preview(
            &store,
            &[
                "acme/old", "acme/a", "ACME/A", "acme/b", "acme/c", "acme/d", "acme/e",
            ],
            cx,
        );
        Recorder::idle(cx);
        modal.update(cx, |m, cx| {
            m.install_selected(cx);
            m.install_selected(cx);
            m.toggle_select_uninstalled(cx);
            assert!(m.is_batch_installing());
        });
        modal
    });
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            assert_eq!(
                modal.read(cx).install_progress().unwrap(),
                &(1, 5, "a".into())
            );
            let a = Recorder::take(cx, "acme/a", InstallMode::Install, None);
            let gate_a = deny(s, a, "a", cx);
            busy(s, cx);
            s.confirm_install_from_gate(&gate_a, cx);
            let retry = Recorder::take(cx, "acme/a", InstallMode::Install, Some("a"));
            assert_eq!(modal.read(cx).install_progress().unwrap().0, 1);
            let history = s.library.history_revision;
            s.receive_install(retry, Ok(make_installed("acme/a", "zip")), cx);
            // An open history panel reloads for the entry this install wrote.
            assert_ne!(s.library.history_revision, history);
            let b = Recorder::take(cx, "acme/b", InstallMode::Install, None);
            let gate_b = deny(s, b, "b", cx);
            assert_eq!(modal.read(cx).install_progress().unwrap().0, 2);
            s.cancel_install_confirm(&gate_b, cx);
            let c = Recorder::take(cx, "acme/c", InstallMode::Install, None);
            s.receive_install(c, Err(AppError::invalid_input("failed").into()), cx);
            busy(s, cx);
            assert_eq!(modal.read(cx).install_progress().unwrap().0, 4);
            let d = Recorder::take(cx, "acme/d", InstallMode::Install, None);
            s.library.upsert_installed(make_installed("acme/e", "zip"));
            s.receive_install(d, Ok(make_installed("acme/d", "zip")), cx);
            Recorder::idle(cx);
            assert!(!modal.read(cx).is_batch_installing());
            assert!(modal.read(cx).install_progress().is_none());
            assert!(s.library.is_installed("acme/a"));
            assert!(s.library.is_installed("acme/d"));
            assert!(s.library.installing_app_ids.is_empty());
            summary(
                s,
                cx,
                NoticeTone::Warning,
                "Collection install: 2 succeeded · 1 failed · 2 skipped or cancelled",
            );
        })
    });
}

#[gpui::test]
fn collection_dropped_while_waiting_never_retries_or_starts_next(cx: &mut TestAppContext) {
    let store = setup(cx);
    let modal = cx.update(|cx| {
        let modal = preview(&store, &["acme/a", "acme/b"], cx);
        modal.update(cx, |m, cx| m.install_selected(cx));
        modal
    });
    let gate = cx.update(|cx| {
        store.update(cx, |s, cx| {
            let job = Recorder::take(cx, "acme/a", InstallMode::Install, None);
            deny(s, job, "a", cx)
        })
    });
    drop(modal);
    cx.run_until_parked();
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.confirm_install_from_gate(&gate, cx);
            Recorder::idle(cx);
            assert!(!s.install_batch_busy());
            assert!(s.library.installing_app_ids.is_empty());
            assert!(s.toast_store().unwrap().read(cx).toasts().is_empty());
        })
    });
}

#[gpui::test]
fn favorite_all_counts_committed_writes_and_preserves_existing_favorites(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    core.social().toggle_favorite("acme/existing").unwrap();
    let mut events = core.events.subscribe();
    let store = setup(cx);
    cx.update(|cx| {
        YeziGlobal::init(cx, core.clone(), tokio);
        let modal = preview(
            &store,
            &["acme/ok", "ACME/OK", "acme/existing", "not a valid id"],
            cx,
        );
        modal.update(cx, |m, cx| m.favorite_all(cx));
        let s = store.read(cx);
        assert_eq!(s.library.favorite_ids.len(), 2);
        assert!(s.library.favorite_ids.contains("acme/ok"));
        assert!(s.library.favorite_ids.contains("acme/existing"));
        summary(
            s,
            cx,
            NoticeTone::Warning,
            "Added 1 apps to favorites, 1 failed",
        );
    });
    assert_eq!(core.social().get_favorites().unwrap().len(), 2);
    assert!(matches!(
        events.try_recv(),
        Ok(yezi_core::events::CoreEvent::AffinityUpdated)
    ));
    assert!(matches!(
        events.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[gpui::test]
fn favorite_all_skips_concurrent_add_after_stale_snapshot(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let store = setup(cx);
    let snapshot = core.social().get_favorites().unwrap();
    let modal = cx.update(|cx| {
        YeziGlobal::init(cx, core.clone(), tokio);
        store.update(cx, |s, _| s.library.set_favorites_from_raw(&snapshot));
        preview(&store, &["ACME/CONCURRENT"], cx)
    });

    // 在 GPUI 读到旧快照之后，另一个操作插入同一条收藏。
    assert!(core.social().toggle_favorite("acme/concurrent").unwrap());
    let before = core.social().get_favorite_entries().unwrap();
    let mut events = core.events.subscribe();

    cx.update(|cx| {
        assert!(!store
            .read(cx)
            .library
            .favorite_ids
            .contains("acme/concurrent"));
        modal.update(cx, |m, cx| m.favorite_all(cx));
        let s = store.read(cx);
        assert!(s.library.favorite_ids.contains("acme/concurrent"));
        summary(
            s,
            cx,
            NoticeTone::Info,
            "All apps in this collection are already favorited",
        );
    });

    assert_eq!(core.social().get_favorite_entries().unwrap(), before);
    assert!(matches!(
        events.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[gpui::test]
fn a_shared_install_keeps_its_directory_across_approval(cx: &mut TestAppContext) {
    let store = setup(cx);
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.start_individual_install(
                InstallRequest {
                    app_id: "acme/tool".into(),
                    asset_name: Some("tool.zip".into()),
                    placement: InstallPlacement::Shared,
                    expected_install_dir: Some("shared".into()),
                    mode: InstallMode::Install,
                    ..Default::default()
                },
                Some("shared".into()),
                cx,
            );
            let first = Recorder::take(cx, "acme/tool", InstallMode::Install, None);
            let gate = deny(s, first, "ok", cx);
            s.confirm_install_from_gate(&gate, cx);
            let retry = Recorder::take(cx, "acme/tool", InstallMode::Install, Some("ok"));
            assert_eq!(retry.request.placement, InstallPlacement::Shared);
            assert_eq!(retry.request.custom_install_dir.as_deref(), Some("shared"));
            assert_eq!(
                retry.request.expected_install_dir.as_deref(),
                Some("shared")
            );
            assert_eq!(
                s.downloads.get("acme/tool").unwrap().placement,
                InstallPlacement::Shared
            );
        })
    });
}

fn offer_file(cx: &App, token: &str) {
    cx.global::<Recorder>()
        .next_consent
        .replace(Some(yezi_core::services::ActionPreview {
            token: token.into(),
            target: "D:/bin/jg.exe".into(),
            detail: "Tool".into(),
        }));
}

#[gpui::test]
fn file_binding_pauses_batch_and_keeps_checksum_approval_separate(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        offer_file(cx, "bind-a");
        s.batch_update_all(&["org/a", "org/b", "org/c"].map(make_update), cx);
    });
    cx.run_until_parked();
    store.update(cx, |s, cx| {
        Recorder::idle(cx);
        assert!(s.downloads.get("org/a").is_none());
        assert!(matches!(
            s.library.uninstall_reviews[0].plan,
            ReviewPlan::Action {
                action: LifecycleAction::BindFile,
                continue_after_consent: true,
                ..
            }
        ));
        offer_file(cx, "bind-b");
        s.respond_uninstall(false, cx);
        assert!(!s.library.installing_app_ids.contains("org/a"));
        assert_eq!(s.library.uninstall_reviews[0].token(), "bind-b");
        s.finish_action("bind-a", Ok(()), cx);
        Recorder::idle(cx);
        s.respond_uninstall(true, cx);
        let job = Recorder::take(cx, "org/b", InstallMode::Update, None);
        assert_eq!(job.request.binding_token.as_deref(), Some("bind-b"));
        let checksum = deny(s, job, "checksum", cx);
        s.confirm_install_from_gate(&checksum, cx);
        let job = Recorder::take(cx, "org/b", InstallMode::Update, Some("checksum"));
        assert!(job.request.binding_token.is_none());
        s.receive_install(job, Ok(make_installed("org/b", "portable_binary")), cx);
        let last = Recorder::take(cx, "org/c", InstallMode::Update, None);
        s.receive_install(last, Ok(make_installed("org/c", "zip")), cx);
        assert!(!s.library.is_updating_all);
        assert!(s.installs.file_updates.is_empty());
        assert!(s.library.installing_app_ids.is_empty());
    });
}

#[gpui::test]
fn failed_or_abandoned_consent_never_resumes_a_transfer(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        offer_file(cx, "expired");
        s.apply_update("org/tool", cx);
        s.respond_uninstall(true, cx);
        let job = Recorder::take(cx, "org/tool", InstallMode::Update, None);
        assert_eq!(job.request.binding_token.as_deref(), Some("expired"));
        s.receive_install(job, Err(AppError::new("file changed").into()), cx);
        assert!(s.library.uninstall_reviews.is_empty());
        assert!(s.library.installing_app_ids.is_empty());
        offer_file(cx, "late");
        s.apply_update("org/tool", cx);
        s.close_reviews(cx);
        s.finish_action("late", Ok(()), cx);
        assert!(s.installs.file_updates.is_empty());
        assert!(s.library.installing_app_ids.is_empty());
        offer_file(cx, "allow");
        s.uninstall_app("org/tool", cx);
        assert!(matches!(
            s.library.uninstall_reviews[0].plan,
            ReviewPlan::Action {
                action: LifecycleAction::AllowRemoval,
                continue_after_consent: true,
                ..
            }
        ));
        s.respond_uninstall(false, cx);
        assert!(s.library.uninstall_reviews.is_empty());
        assert!(s.library.uninstalling_app_ids.is_empty());
        Recorder::idle(cx);
    });
}

#[gpui::test]
async fn granting_permission_fetches_a_separate_preview_without_removing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (runtime, core) = make_test_core(dir.path());
    let store = setup(cx);
    let id = "org/tool";
    let file = dir.path().join("fixture");
    std::fs::write(&file, b"untouched").unwrap();
    let mut app = make_installed(id, "portable_zip");
    app.install_scope = Some(yezi_core::models::InstallScope::YeziPortable);
    app.install_path = file.display().to_string();
    core.state.db().unwrap().save_installed_app(&app).unwrap();
    cx.update(|cx| YeziGlobal::init(cx, core.clone(), runtime.clone()));
    store.update(cx, |s, cx| {
        offer_file(cx, "grant");
        s.uninstall_app(id, cx);
        s.library.uninstall_reviews[0].busy = true;
        s.finish_action("grant", Ok(()), cx);
        assert!(s.library.uninstalling_app_ids.contains(id));
    });
    cx.condition(&store, |s, _| s.library.uninstalling_app_ids.is_empty())
        .await;
    store.update(cx, |s,cx| {
        assert_eq!(s.library.uninstall_reviews.len(), 1);
        let review = &s.library.uninstall_reviews[0];
        assert!(matches!(&review.plan, ReviewPlan::Removal(UninstallOutcome::Confirm { token, target, .. })
            if token != "grant" && target == &app.install_path));
        s.respond_uninstall(false, cx);
        assert!(s.library.uninstall_reviews.is_empty());
    });
    assert_eq!(std::fs::read(&file).unwrap(), b"untouched");
}

#[gpui::test]
fn update_preflight_failure_remains_locatable_without_dispatch(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        cx.global::<Recorder>()
            .next_consent_error
            .replace(Some(AppError::new("Cannot inspect existing file")));
        s.batch_update_all(&["org/a", "org/b"].map(make_update), cx);
    });
    cx.run_until_parked();
    store.update(cx, |s, cx| {
        let failed = s.downloads.get("org/a").unwrap();
        assert_eq!(failed.status, DownloadTaskStatus::Error);
        assert_eq!(failed.expected_version.as_deref(), Some("v2.0.0"));
        assert_eq!(failed.mode, DownloadTaskMode::Update);
        assert_eq!(
            failed.message.as_deref(),
            Some("Cannot inspect existing file")
        );
        busy(s, cx);
        let job = Recorder::take(cx, "org/b", InstallMode::Update, None);
        s.receive_install(job, Ok(make_installed("org/b", "zip")), cx);
        summary(
            s,
            cx,
            NoticeTone::Warning,
            "Batch update: 1 succeeded · 1 failed · 0 skipped or cancelled",
        );
        s.retry_download_task(s.downloads.get("org/a").unwrap().clone(), cx);
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let retry = Recorder::take(cx, "org/a", InstallMode::Update, None);
        assert_eq!(retry.request.expected_version.as_deref(), Some("v2.0.0"));
    });
}

#[gpui::test]
fn binding_failure_counts_as_failure_and_cancel_advances(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        offer_file(cx, "cancel");
        s.batch_update_all(&["org/a", "org/b", "org/c"].map(make_update), cx);
    });
    cx.run_until_parked();
    store.update(cx, |s, cx| {
        offer_file(cx, "expired");
        s.respond_uninstall(false, cx);
        s.respond_uninstall(true, cx);
        let job = Recorder::take(cx, "org/b", InstallMode::Update, None);
        assert_eq!(job.request.binding_token.as_deref(), Some("expired"));
        s.receive_install(job, Err(AppError::new("expired binding").into()), cx);
        let job = Recorder::take(cx, "org/c", InstallMode::Update, None);
        s.receive_install(job, Ok(make_installed("org/c", "zip")), cx);
        let failed = s.downloads.get("org/b").expect("per-app failed receipt");
        assert_eq!(failed.status, DownloadTaskStatus::Error);
        assert_eq!(failed.message.as_deref(), Some("expired binding"));
        assert!(!s.library.is_updating_all);
        assert!(s.library.installing_app_ids.is_empty());
        summary(
            s,
            cx,
            NoticeTone::Warning,
            "Batch update: 1 succeeded · 1 failed · 1 skipped or cancelled",
        );
    });
}

#[gpui::test]
fn checksum_waits_for_another_apps_binding_and_closing_discards_gates(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        s.apply_update("org/a", cx);
        let a = Recorder::take(cx, "org/a", InstallMode::Update, None);
        offer_file(cx, "bind-b");
        s.apply_update("org/b", cx);
        s.receive_install(
            a,
            Err(InstallFailure {
                error: AppError::unverified_checksum("org/a", "a.zip"),
                approval: Some("lease".into()),
            }),
            cx,
        );
        assert!(!s.has_blocking_modal());
        assert_eq!(s.library.uninstall_reviews[0].token(), "bind-b");
        s.respond_uninstall(true, cx);
        let b = Recorder::take(cx, "org/b", InstallMode::Update, None);
        assert_eq!(b.request.binding_token.as_deref(), Some("bind-b"));
        assert!(s.has_blocking_modal());
        s.receive_install(b, Ok(make_installed("org/b", "zip")), cx);
        s.close_reviews(cx);
        assert!(s.library.installing_app_ids.is_empty());
        assert!(!s.has_blocking_modal());
        Recorder::idle(cx);
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn rendered_file_review_cancels_then_binds_exactly_once(cx: &mut TestAppContext) {
    use gpui::{px, size, Modifiers, MouseButton, VisualTestContext};
    use gpui_component::Root;
    let (store, handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            crate::shell::init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            cx.set_global(Recorder::default());
            let store = AppStore::init(cx);

            let shell = cx.new(|cx| crate::shell::MainShellView::new(store.clone(), window, cx));

            (store, Root::new(shell, window, cx))
        });
    let mut window = VisualTestContext::from_window(handle.into(), cx);
    window.simulate_resize(size(px(1240.), px(840.)));
    for token in ["cancel", "bind"] {
        store.update(&mut window, |s, cx| {
            offer_file(cx, token);
            s.apply_update("org/tool", cx);
        });
        window.run_until_parked();
        window.update(|win, cx| {
            win.refresh();
            win.draw(cx).clear(cx);
        });
        let point = window.debug_bounds("review-confirm").unwrap().center();
        if token == "cancel" {
            window.simulate_keystrokes("escape");
            window.run_until_parked();
            store.read_with(&window, |s, cx| {
                Recorder::idle(cx);
                assert!(s.library.installing_app_ids.is_empty());
            });
        } else {
            window.simulate_mouse_down(point, MouseButton::Left, Modifiers::none());
            window.simulate_mouse_up(point, MouseButton::Left, Modifiers::none());
            window.run_until_parked();
            store.read_with(&window, |s, cx| {
                let job = Recorder::take(cx, "org/tool", InstallMode::Update, None);
                assert_eq!(job.request.binding_token.as_deref(), Some("bind"));
                assert!(s.library.uninstall_reviews.is_empty());
            });
        }
    }
}

#[gpui::test]
fn pkg_gui_and_cli_use_the_same_pending_and_late_confirmed_receipts(cx: &mut TestAppContext) {
    use yezi_core::models::{DownloadProgressPayload, DownloadState, DownloadTask, InstallScope};
    let store = setup(cx);
    store.update(cx, |s, cx| {
        for (id, path, method, asset) in [
            (
                "sample/pkg-gui",
                "/Applications/Fixture.app/Contents/MacOS/Fixture",
                "pkg",
                "Fixture.pkg",
            ),
            (
                "sample/pkg-cli",
                "/usr/local/bin/fixture",
                "pkg",
                "Fixture.pkg",
            ),
            (
                "sample/msi-user",
                r"C:\Users\Test\AppData\Local\Programs\Fixture\Fixture.exe",
                "msi",
                "Fixture.msi",
            ),
            (
                "sample/msi-machine",
                r"C:\Program Files\Fixture\Fixture.exe",
                "msi",
                "Fixture.msi",
            ),
        ] {
            let mut installed = make_installed(id, method);
            installed.install_scope = Some(InstallScope::SystemInstaller);
            installed.install_path = path.into();
            installed.version = "1.0".into();
            s.library.upsert_installed(installed.clone());
            for (error, status) in [
                (
                    AppError::AuthorizationCancelled,
                    DownloadTaskStatus::Cancelled,
                ),
                (
                    AppError::new("无法拉起系统安装程序"),
                    DownloadTaskStatus::Error,
                ),
                (
                    AppError::InstallNeedsVerification,
                    DownloadTaskStatus::Pending,
                ),
            ] {
                s.install_app_with_options(id, Some(asset.into()), None, true, cx);
                let job = Recorder::take(cx, id, InstallMode::Update, None);
                s.receive_install(job, Err(error.into()), cx);
                assert_eq!(s.downloads.get(id).unwrap().status, status);
                assert_eq!(
                    s.library
                        .installed_apps
                        .iter()
                        .find(|row| row.app_id == id)
                        .unwrap()
                        .version,
                    "1.0"
                );
            }
            let attempt = s.downloads.get(id).unwrap().attempt_id.unwrap();
            let mut proof = DownloadTask::from_progress(
                DownloadProgressPayload {
                    attempt_id: Some(attempt),
                    task_id: id.into(),
                    state: DownloadState::Verified,
                    downloaded_bytes: 100,
                    total_bytes: 100,
                    speed_bytes_per_sec: 0,
                    message: None,
                    file_name: Some(asset.into()),
                },
                1,
            );
            s.downloads
                .apply_resync_snapshot(std::slice::from_ref(&proof), |_| unreachable!());
            assert_eq!(
                s.downloads.get(id).unwrap().status,
                DownloadTaskStatus::Pending
            );
            proof.install_reconciled = true;
            proof.attempt_id = Some(attempt.wrapping_sub(1));
            s.downloads
                .apply_resync_snapshot(std::slice::from_ref(&proof), |_| unreachable!());
            assert_eq!(
                s.downloads.get(id).unwrap().status,
                DownloadTaskStatus::Pending
            );
            proof.attempt_id = Some(attempt);
            installed.version = "2.0".into();
            s.library.upsert_installed(installed);
            s.downloads
                .apply_resync_snapshot(&[proof], |_| unreachable!());
            assert!(!s.downloads.get(id).unwrap().visible_in_downloads());
            assert_eq!(
                s.library
                    .installed_apps
                    .iter()
                    .find(|row| row.app_id == id)
                    .unwrap()
                    .install_path,
                path
            );
            Recorder::idle(cx);
        }
    });
}

#[gpui::test]
fn lifecycle_guard_an_already_current_package_is_skipped(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| s.batch_update_all(&[make_update("org/a")], cx));
    cx.run_until_parked();
    store.update(cx, |s, cx| {
        let job = Recorder::take(cx, "org/a", InstallMode::Update, None);
        s.receive_install(job, Err(AppError::AlreadyCurrent.into()), cx);
        assert!(s.downloads.get("org/a").is_none());
        summary(
            s,
            cx,
            NoticeTone::Warning,
            "Batch update: 0 succeeded · 0 failed · 1 skipped or cancelled",
        );
    });
}

#[gpui::test]
fn batch_preserves_two_pending_receipts_without_retry(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        s.batch_update_all(&["org/a", "org/b", "org/c"].map(make_update), cx)
    });
    cx.run_until_parked();
    store.update(cx, |s, cx| {
        for (id, error) in [
            ("org/a", AppError::RestartRequired(3010)),
            ("org/b", AppError::InstallNeedsVerification),
        ] {
            let job = Recorder::take(cx, id, InstallMode::Update, None);
            s.receive_install(job, Err(error.into()), cx);
            assert!(!s.library.is_installed(id));
            let task = s.downloads.get(id).expect("pending task");
            assert_eq!(task.status, crate::stores::DownloadTaskStatus::Pending);
            assert_eq!(
                task.last_core_state,
                Some(if id == "org/a" {
                    yezi_core::models::DownloadState::RestartRequired
                } else {
                    yezi_core::models::DownloadState::InstallNeedsVerification
                })
            );
            assert!(!task.is_tampered());
        }
        let job = Recorder::take(cx, "org/c", InstallMode::Update, None);
        s.receive_install(job, Ok(make_installed("org/c", "zip")), cx);
        Recorder::idle(cx);
        summary(
            s,
            cx,
            NoticeTone::Warning,
            "Batch: 1 succeeded · 2 pending verification · 0 failed · 0 skipped or cancelled",
        );
    });
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[gpui::test]
async fn manual_archive_returns_real_facade_rejection_to_gpui_task(cx: &mut TestAppContext) {
    mod fixture {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/installer_shell.rs"
        ));
    }
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let downloads = tempfile::tempdir().unwrap();
    {
        let (_runtime, original) = make_test_core(dir.path());
        fixture::seed_pending(&original);
    }
    let (runtime, core) = make_test_core(dir.path());
    let listener = fixture::seed(&core, downloads.path());
    let store = cx.update(|cx| {
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, core.clone(), runtime);
        cx.new(|cx| AppStore::new(cx))
    });
    for _ in 0..2 {
        store.update(cx, |s, cx| {
            s.library.installed_loaded = false;
            s.refresh_installed_apps(cx);
        });
        cx.condition(&store, |s, _| s.library.installed_loaded)
            .await;
        store.update(cx, |s, _| {
            assert!(s.library.install_load_error.is_none());
            assert!(
                !s.library.is_installed("fixture/restart")
                    && !s.library.is_installed("fixture/recheck")
            );
        });
        fixture::assert_pending(&core.installer().uninstall_history_page(0, 25).unwrap());
        assert!(core.installer().downloads_snapshot().is_empty());
    }
    store.update(cx, |s, cx| {
        s.install_app_with_options(fixture::APP, Some(fixture::ASSET.into()), None, false, cx)
    });
    cx.condition(&store, |s, _| {
        s.downloads
            .get(fixture::APP)
            .is_some_and(|t| t.status == DownloadTaskStatus::Error)
    })
    .await;
    store.update(cx, |s, _| {
        let task = s.downloads.get(fixture::APP).unwrap();
        fixture::assert_rejection(
            task.message.as_deref().unwrap(),
            &listener,
            downloads.path(),
        );
        assert!(!s.library.is_installed(fixture::APP));
        assert!(s.library.installing_app_ids.is_empty());
    });
    assert!(core
        .state
        .db()
        .unwrap()
        .get_installed_app(fixture::APP)
        .unwrap()
        .is_none());
}

#[path = "../../../../../../../tests/fixtures/download_order.rs"]
mod download_order;
#[gpui::test]
fn interleaved_command_order_through_real_gpui_receipts_and_event_pump(cx: &mut TestAppContext) {
    use crate::stores::DownloadTaskMode;
    use yezi_core::models::{DownloadState, DownloadTask};
    let store = setup(cx);
    store.update(cx, |s, cx| {
        let mut attempts = std::collections::HashMap::new();
        for step in download_order::steps() {
            let key = step.app.as_str();
            if step.op == "start" {
                let at = s.downloads.begin_command(
                    key,
                    DownloadTaskMode::DownloadOnly,
                    None,
                    None,
                    Default::default(),
                    Default::default(),
                );
                attempts.insert(step.attempt, at);
                continue;
            }
            let f = step.frame(attempts[&step.attempt]);
            match step.op.as_str() {
                "event" => {
                    s.handle_core_event(&yezi_core::events::CoreEvent::DownloadProgress(f), cx)
                }
                "snapshot" => s.downloads.apply_resync_snapshot(
                    &[DownloadTask::from_progress(f, 1)],
                    |_| unreachable!(),
                ),
                "mismatch" => s.receive_download(
                    key,
                    Err(AppError::IntegrityMismatch("digest differs".into())),
                    cx,
                ),
                "ok" => s.receive_download(
                    key,
                    Ok(DownloadAssetResult {
                        source_token: None,
                        file_path: "/cache/tool.zip".into(),
                        file_name: "tool.zip".into(),
                        dir: "/cache".into(),
                        sha256: "a".repeat(64),
                        verified: true,
                    }),
                    cx,
                ),
                _ => unreachable!(),
            }
            let task = s.downloads.get(key).unwrap();
            if step.op == "mismatch" || step.state == Some(DownloadState::Cancelled) {
                assert!(task.is_tampered());
            }
            if step.op == "snapshot" {
                assert_eq!(task.last_core_state, Some(DownloadState::Verifying));
            }
            if step.op == "ok" {
                assert_eq!(task.status, DownloadTaskStatus::Completed);
                assert_eq!(task.verified, Some(true));
            }
            if step.attempt == 11 && step.state == Some(DownloadState::Error) {
                assert_eq!(task.status, DownloadTaskStatus::Downloading);
                assert!(!task.is_tampered());
            }
        }
    });
}

#[gpui::test]
fn checksum_gate_window_uses_public_copy_but_retries_the_private_ticket(cx: &mut TestAppContext) {
    use crate::modals::install_confirm::InstallConfirmDialog;
    use gpui::{AppContext as _, VisualTestContext};
    let id = "acme/tool";
    let token = "a".repeat(64);
    let store = setup(cx);
    let gate = store.update(cx, |s, cx| {
        s.install_app_with_options(id, Some("tool.zip".into()), None, false, cx);
        let job = Recorder::take(cx, id, InstallMode::Install, None);
        deny(s, job, &token, cx)
    });
    let (dialog, window) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            let dialog = cx.new(|cx| InstallConfirmDialog::new(store.clone(), gate, window, cx));
            (
                dialog.clone(),
                gpui_component::Root::new(dialog, window, cx),
            )
        });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let shown = format!("{:?}", dialog.read(cx).resolve_display_fields(cx));
        for expected in [
            "tool.zip",
            id,
            t(Locale::EnUs, "install_confirm.title"),
            t(Locale::EnUs, "install_confirm.unverified_source"),
        ] {
            assert!(
                shown.contains(expected),
                "missing public display field {expected}"
            );
        }
        assert!(!shown.contains(&token) && !shown.contains("install-approval"));
        dialog.update(cx, |dialog, cx| dialog.trigger_confirm(window, cx));
    });
    store.update(&mut vcx, |s, cx| {
        let job = Recorder::take(cx, id, InstallMode::Install, Some(&token));
        s.receive_install(
            job,
            Err(AppError::PackageCommand {
                tool: "pkexec".into(),
                exit_code: Some(127),
                diagnostic: format!("authorization denied\ninstall-approval:{token}"),
            }
            .into()),
            cx,
        );
        let task = s.downloads.get(id).unwrap();
        assert_eq!(task.status, DownloadTaskStatus::Error);
        assert!(!task.message.as_deref().unwrap().contains(&token));
        let toasts = s.toast_store().unwrap().read(cx).toasts();
        assert_eq!(toasts.len(), 1);
        assert!(
            toasts[0].text.contains("authorization denied") && !toasts[0].text.contains(&token)
        );
    });
}

#[gpui::test]
fn rendered_default_and_explicit_install_preserve_distinct_retry_intents(cx: &mut TestAppContext) {
    use crate::modals::AppDetailModal;
    use gpui::{AppContext as _, VisualTestContext};
    use yezi_core::models::{AppDetail, ReleaseAsset};
    let id = "acme/tool";
    let store = setup(cx);
    let (os, kind, ext) = match crate::utils::app_helper::host_os() {
        "windows" => ("windows", "msi", "msi"),
        "macos" => ("macos", "pkg", "pkg"),
        _ => ("linux", "deb", "deb"),
    };
    let asset = |side: &str, recommended| -> ReleaseAsset {
        let mut asset:ReleaseAsset=serde_json::from_value(serde_json::json!({"name":format!("tool-{side}.{ext}"),"download_url":format!("https://example.invalid/{side}"),"size_bytes":8_000_000,
            "kind":kind,"os":os,"arch":"universal","recommended":recommended,"upstream_id":"42"})).unwrap();
        use yezi_core::models::{ActionAvailability as A, ReleaseActions};
        asset.actions = Some(ReleaseActions {
            observed_package_choice: None,
            default_selected: None,
            install: A::Available,
            update: A::Available,
            download: A::Available,
            uninstall: A::Available,
        });
        asset
    };
    let a = asset("primary", true);
    let b = asset("other", false);
    let target: yezi_core::models::SharedReleaseTarget =
        serde_json::from_value(serde_json::json!({
            "app_id":id,"repo":"other/builds","id":"R1","tag":"v2","default_asset":a.name,
            "assets":{(a.name.clone()):"one",(b.name.clone()):"two"}
        }))
        .unwrap();
    let detail = AppDetail {
        release_target: Some(target.clone()),
        release: None,
        core: make_summary(id, &[os]).core,
        changelog: String::new(),
        readme_markdown: String::new(),
        readme_variants: None,
        releases: vec![b.clone(), a],
        cached_at: Some(1),
        is_stale: None,
        is_private: false,
    };
    let secondary_index = crate::modals::app_detail::asset_list::prepare_sorted_assets(
        &detail.releases,
        Some("tool"),
        None,
    )
    .all_sorted
    .iter()
    .position(|asset| asset.name == b.name)
    .expect("secondary release row");
    let secondary_row = ["detail-asset-action-0", "detail-asset-action-1"][secondary_index];
    let (modal, window) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
            let modal = cx.new(|cx| AppDetailModal::new(store.clone(), id.into(), false, cx));
            (modal.clone(), gpui_component::Root::new(modal, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    modal.update(&mut vcx, |m, cx| {
        assert!(m.apply_loaded_detail(m.req_seq(), detail, cx));
    });
    // The real retry entry requires a live facade even when the last dispatch
    // boundary is recorded. Attach it after injecting the initial loaded page:
    // the UI must never contact a real repository for this test.
    let dir = tempfile::tempdir().unwrap();
    let (runtime, core) = make_test_core(dir.path());
    vcx.update(|_, cx| YeziGlobal::init(cx, core, runtime));
    for expected in [None, Some(b.name.as_str())] {
        if expected.is_some() {
            // Only the non-default of the two fixture rows has a Choose button.
            for selector in [
                "detail-toggle-all-assets",
                secondary_row,
                "detail-toggle-all-assets",
            ] {
                vcx.run_until_parked();
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
                let row = vcx
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("missing {selector}"));
                vcx.simulate_click(row.center(), gpui::Modifiers::none());
            }
        }
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let button = vcx
            .debug_bounds("detail-primary-action-btn")
            .expect("existing install button");
        vcx.simulate_click(button.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        store.update(&mut vcx, |s, cx| {
            assert!(
                cx.global::<Recorder>().attempt.borrow().is_some(),
                "rendered install action must dispatch {expected:?}"
            );
            let job = Recorder::take(cx, id, InstallMode::Install, None);
            assert_eq!(job.request.asset_name.as_deref(), expected);
            assert_eq!(job.request.release_target.as_ref(), Some(&target));
            assert!(!job.request.quick_install);
            s.receive_install(
                job,
                Err(AppError::new("fixture transport unavailable").into()),
                cx,
            );
            let task = s.downloads.get(id).unwrap().clone();
            s.retry_download_task(task, cx);
            assert!(
                cx.global::<Recorder>().attempt.borrow().is_some(),
                "failed-row retry must dispatch {expected:?}"
            );
            let retry = Recorder::take(cx, id, InstallMode::Install, None);
            assert_eq!(retry.request.asset_name.as_deref(), expected);
            assert_eq!(retry.request.release_target.as_ref(), Some(&target));
            assert!(!retry.request.quick_install);
            s.receive_install(
                retry,
                Err(AppError::new("fixture transport unavailable").into()),
                cx,
            );
        });
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[gpui::test]
async fn linux_portable_queue_reopens_installs_updates_and_uninstalls(cx: &mut TestAppContext) {
    mod portable {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/portable_shell.rs"
        ));
    }
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bin");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("settings.json"), b"user prefs").unwrap();
    for (i, version) in ["1.0.0", "2.0.0"].into_iter().enumerate() {
        let (runtime, core) = make_test_core(dir.path());
        let server = portable::publish(&core, dir.path(), version);
        let store = cx.update(|cx| {
            Locale::init(cx, Locale::EnUs);
            YeziGlobal::init(cx, core.clone(), runtime.clone());
            cx.new(|cx| AppStore::new(cx))
        });
        store.update(cx, |s, cx| s.refresh_installed_apps(cx));
        cx.condition(&store, |s, _| s.library.installed_loaded)
            .await;
        store.update(cx, |s, cx| {
            assert!(s.library.install_load_error.is_none());
            assert_eq!(
                s.library
                    .installed_apps
                    .iter()
                    .find(|a| a.app_id == portable::APP)
                    .map(|a| a.version.as_str()),
                (i > 0).then_some("1.0.0")
            );
            s.start_individual_install(
                InstallRequest {
                    app_id: portable::APP.into(),
                    asset_name: Some(portable::ASSET.into()),
                    placement: if i == 0 {
                        InstallPlacement::Shared
                    } else {
                        InstallPlacement::Portable
                    },
                    expected_install_dir: (i == 0).then(|| path.display().to_string()),
                    mode: install_mode_for_update_flag(i > 0),
                    ..Default::default()
                },
                (i == 0).then(|| path.clone()),
                cx,
            );
        });
        cx.condition(&store, |s, _| {
            s.downloads.get(portable::APP).is_some_and(|t| {
                t.status == DownloadTaskStatus::Error
                    || !s.library.installing_app_ids.contains(portable::APP)
            })
        })
        .await;
        store.update(cx, |s, _| {
            assert_ne!(
                s.downloads.get(portable::APP).unwrap().status,
                DownloadTaskStatus::Error,
                "{:?}",
                s.downloads.get(portable::APP).unwrap().message
            );
        });
        assert!(core
            .installer()
            .downloads_snapshot()
            .iter()
            .any(|row| row.task_id == portable::APP
                && row.state == yezi_core::models::DownloadState::Verified));
        portable::version_at(&path, version);
        server.join().unwrap();
    }
    let (runtime, core) = make_test_core(dir.path());
    runtime.block_on(portable::uninstall_without_backup(&core, &path));
}

#[gpui::test]
fn unfinished_official_windows_uninstall_keeps_both_scope_rows(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        let mut target = make_installed("sample/user", "msi");
        let mut other = make_installed("sample/machine", "msi");
        for row in [&mut target, &mut other] {
            row.app_name = "Fixture".into();
            row.install_scope = Some(yezi_core::models::InstallScope::SystemInstaller);
        }
        target.install_path = r"C:\Users\Test\AppData\Local\Programs\Fixture\Fixture.exe".into();
        other.install_path = r"C:\Program Files\Fixture\Fixture.exe".into();
        for row in [&target, &other] {
            s.library.upsert_installed(row.clone());
        }
        let id = target.app_id.clone();
        s.library.uninstalling_app_ids.insert(id.clone());
        s.finish_uninstall(
            id.clone(),
            target.app_name.clone(),
            Ok(UninstallOutcome::Confirm {
                app_id: id.clone(),
                name: target.app_name.clone(),
                version: target.version.clone(),
                source: "windows".into(),
                external_single_file: false,
                target: target.install_path.clone(),
                package: None,
                uninstaller: None,
                token: "original-user-instance".into(),
                purge: false,
            }),
            UninstallStage::Preview,
            None,
            cx,
        );
        assert!(
            matches!(s.library.uninstall_reviews.front().map(|r|&r.plan),
            Some(ReviewPlan::Removal(UninstallOutcome::Confirm{app_id,target:p,token,..}))
            if app_id==&id && p==&target.install_path && token=="original-user-instance")
        );
        s.respond_uninstall(false, cx);
        s.library.uninstalling_app_ids.insert(id.clone());
        s.finish_uninstall(
            id,
            target.app_name.clone(),
            Err(AppError::new("original registration still present")),
            UninstallStage::Preview,
            None,
            cx,
        );
        assert!(s.library.is_installed(&target.app_id));
        assert!(s.library.is_installed(&other.app_id));
    });
}

#[derive(Clone)]
struct FeaturedActionFixture(Entity<AppStore>, String);
impl Render for FeaturedActionFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::views::featured::HeroBanner::new(
            "fixture-hero",
            make_summary(&self.1, &[crate::utils::app_helper::host_os()]),
            "Fixture",
            self.0.clone(),
        )
    }
}

#[gpui::test]
fn featured_and_installed_actions_emit_common_release_intents(cx: &mut TestAppContext) {
    use gpui::{AppContext as _, VisualTestContext};
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../tests/fixtures/selection_entry_release.json"
    ))
    .unwrap();
    let id = fixture["app_id"].as_str().unwrap();
    let store = setup(cx);
    let (_, home) = crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        gpui_component::init(cx);
        crate::theme::init(cx);
        let fixture = cx.new(|_| FeaturedActionFixture(store.clone(), id.into()));
        ((), gpui_component::Root::new(fixture, window, cx))
    });
    fn click(vcx: &mut VisualTestContext, selector: &'static str) {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        vcx.simulate_click(bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
    }
    let assert_request = |entry: &str, s: &mut AppStore, cx: &mut Context<AppStore>| {
        let expected = &fixture["intents"][entry];
        let mode = if expected["mode"] == "install" {
            InstallMode::Install
        } else {
            InstallMode::Update
        };
        let job = Recorder::take(cx, id, mode, None);
        assert_eq!(
            job.request.asset_name.as_deref(),
            expected["asset"].as_str(),
            "{entry}"
        );
        assert_eq!(job.in_batch, entry == "batch");
        s.receive_install(job, Err(AppError::new("fixture boundary").into()), cx);
    };
    let mut home = VisualTestContext::from_window(home.into(), cx);
    click(&mut home, "featured-hero-install");
    store.update(&mut home, |s, cx| {
        assert_request("home", s, cx);
        s.downloads.dismiss_task(id);
    });
    store.update(cx, |s, cx| {
        s.library
            .set_installed_apps(vec![make_installed(id, "portable_zip")]);
        s.library.replace_updates(vec![make_update(id).into()]);
        cx.notify();
    });
    let (_, list) = crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        let v = cx.new(|cx| crate::views::installed::InstalledView::new(store.clone(), window, cx));
        ((), gpui_component::Root::new(v, window, cx))
    });
    let mut list = VisualTestContext::from_window(list.into(), cx);
    const ROW: &str = "row-upd-acme/studio";
    assert_eq!(ROW, format!("row-upd-{id}"));
    click(&mut list, ROW);
    store.update(&mut list, |s, cx| {
        assert_request("list", s, cx);
        s.downloads.dismiss_task(id);
    });
    // 只点「全部更新」不会开始，连点两下也一样；在面板里确认后才开始。
    for _ in 0..3 {
        click(&mut list, "installed-update-all-btn");
        assert!(!store.read_with(&list, |s, _| s.install_batch_busy()));
    }
    click(&mut list, "installed-update-all-start");
    store.update(&mut list, |s, cx| assert_request("batch", s, cx));
}

#[gpui::test]
fn split_batch_skips_changed_release_and_continues(cx: &mut TestAppContext) {
    let store = setup(cx);
    store.update(cx, |s, cx| {
        let targets = ["a/one", "b/two"].map(make_update).to_vec();
        s.library
            .replace_updates(targets.iter().cloned().map(Into::into).collect());
        s.batch_update_all(&targets, cx)
    });
    store.update(cx, |s, cx| {
        let first = Recorder::take(cx, "a/one", InstallMode::Update, None);
        s.receive_install(first, Err(yezi_core::AppError::ReleaseChanged.into()), cx);
        let batch = s.installs.batch.as_ref().unwrap();
        assert_eq!((batch.failed, batch.skipped), (0, 1));
        let second = Recorder::take(cx, "b/two", InstallMode::Update, None);
        s.receive_install(second, Ok(make_installed("b/two", "zip")), cx);
        assert!(!s.install_batch_busy());
        assert_eq!(
            s.downloads.get("b/two").unwrap().status,
            DownloadTaskStatus::Completed
        );
    });
}

#[gpui::test]
fn split_catalog_sync_discards_stream_and_open_batch_even_at_same_version(cx: &mut TestAppContext) {
    let store = setup(cx);
    let mut old = make_update("acme/tool");
    old.release_target=Some(serde_json::from_value(serde_json::json!({"app_id":"acme/tool","repo":"old/builds","id":"R1","tag":old.latest_version})).unwrap());
    store.update(cx, |s, cx| {
        s.library.replace_updates(vec![old.clone().into()]);
        s.handle_core_event(&yezi_core::events::CoreEvent::CatalogSynced, cx);
        s.handle_core_event(
            &yezi_core::events::CoreEvent::UpdateItemFound(std::sync::Arc::new(old.clone())),
            cx,
        );
        assert!(s.library.updates.is_empty());
        assert_eq!(s.sidebar_updates_count(), 0);
        s.apply_update("acme/tool", cx);
        let mut next = old.clone();
        std::sync::Arc::make_mut(next.release_target.as_mut().unwrap()).repo = "new/builds".into();
        s.library.replace_updates(vec![next.into()]);
        s.batch_update_all(&[old], cx);
    });
    cx.run_until_parked();
    cx.read(Recorder::idle);
}

#[gpui::test]
#[ignore = "requires the catalog round trip in scripts/test-release-repo.mjs"]
fn split_confirm_displayed_release_in_both_catalog_modes(cx: &mut TestAppContext) {
    let dir = std::env::var("YEZI_052_FIXTURE_DIR").unwrap();
    let root = std::path::Path::new(&dir);
    let store = setup(cx);
    for repo in ["cumora", "rustdesk"] {
        let raw: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join(format!("{repo}.detail.json"))).unwrap(),
        )
        .unwrap();
        let mut detail: yezi_core::models::AppDetail = serde_json::from_value(raw.clone()).unwrap();
        for (asset, row) in detail
            .releases
            .iter_mut()
            .zip(raw["releases"].as_array().unwrap())
        {
            asset.actions = serde_json::from_value(row["actions"].clone()).unwrap();
        }
        let selected = crate::modals::app_detail::asset_list::prepare_sorted_assets_for_host(
            &detail.releases,
            Some(repo),
            None,
            "windows",
            "x86_64",
        )
        .primary
        .unwrap();
        let target = detail.release_target.unwrap();
        assert_eq!(target.default_asset.as_ref(), Some(&selected.name));
        assert_eq!(detail.release.unwrap().id.as_ref(), Some(&target.id));
        store.update(cx, |s, cx| {
            s.install_detail_asset(&detail.core.id, None, Some(target), false, cx);
            let job = Recorder::take(cx, &detail.core.id, InstallMode::Install, None);
            assert!(job.request.asset_name.is_none());
            assert!(!job.request.quick_install);
            std::fs::write(
                root.join(format!("{repo}.gpui.json")),
                serde_json::to_vec(&job.request.release_target).unwrap(),
            )
            .unwrap();
            s.receive_install(job, Err(AppError::ReleaseChanged.into()), cx);
        });
    }
}
