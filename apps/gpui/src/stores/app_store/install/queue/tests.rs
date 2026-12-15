//! 只替换发往安装器的异步边界，逐次投递合成回执。真实按钮入口和门禁回调共用生产状态。
use super::*;
use crate::stores::tests::{make_installed, make_summary, make_test_core, make_update};
use crate::stores::DownloadTaskStatus;
use gpui::TestAppContext;
use std::cell::RefCell;
use yezi_core::AppError;

#[derive(Default)]
pub(super) struct Recorder(RefCell<Option<(InstallJob, Option<String>)>>);
impl Global for Recorder {}

impl Recorder {
    pub(super) fn record(&self, job: InstallJob, approval: Option<String>) {
        assert!(
            self.0.replace(Some((job, approval))).is_none(),
            "overlapping attempts"
        );
    }

    fn take(cx: &App, id: &str, mode: InstallMode, approval: Option<&str>) -> InstallJob {
        let (job, actual) = cx.global::<Recorder>().0.take().expect("one attempt");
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
        assert!(cx.global::<Recorder>().0.borrow().is_none());
    }
}

fn setup(cx: &mut TestAppContext) -> Entity<AppStore> {
    cx.update(|cx| {
        Locale::init(cx, Locale::EnUs);
        cx.set_global(Recorder::default());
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
fn cancel_download_tracks_only_a_live_transfer_and_waits_for_the_receipt(cx: &mut TestAppContext) {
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
            assert!(!s.downloads.get(id).unwrap().is_cancelling);
            let (guard, rx) = tokio.block_on(yezi_core::installer::with_download_attempt(
                attempt,
                async { core.state.downloads.register(id) },
            ));
            s.cancel_download(id, cx);
            assert!(*rx.borrow());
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
            let targets = ["Acme/A", "acme/b", "acme/c"].map(make_update).to_vec();
            s.batch_update_all(targets.clone(), cx);
            s.batch_update_all(targets, cx);
            busy(s, cx);
        })
    });
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            let first = Recorder::take(cx, "Acme/A", InstallMode::Update, None);
            let gate_a = deny(s, first, "lease-a", cx);
            busy(s, cx);
            assert!(s.library.is_updating_all);
            assert!(s.downloads.get("acme/b").is_none());
            s.confirm_install_from_gate(&gate_a, cx);
            s.confirm_install_from_gate(&gate_a, cx);
            let retry = Recorder::take(cx, "Acme/A", InstallMode::Update, Some("lease-a"));
            busy(s, cx);
            assert!(s.downloads.get("acme/b").is_none());
            s.receive_install(retry, Ok(make_installed("acme/a", "zip")), cx);
            let second = Recorder::take(cx, "acme/b", InstallMode::Update, None);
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
            s.receive_install(retry, Ok(make_installed("acme/a", "zip")), cx);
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
fn uninstall_review_single_file_keeps_exact_target_across_approval(cx: &mut TestAppContext) {
    let store = setup(cx);
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.install_with_destination(
                "acme/tool",
                Some("tool.zip".into()),
                Some("shared".into()),
                Some("renamed".into()),
                false,
                cx,
            );
            let first = Recorder::take(cx, "acme/tool", InstallMode::Install, None);
            let gate = deny(s, first, "ok", cx);
            s.confirm_install_from_gate(&gate, cx);
            let retry = Recorder::take(cx, "acme/tool", InstallMode::Install, Some("ok"));
            assert_eq!(retry.request.single_file_name.as_deref(), Some("renamed"));
            assert_eq!(retry.request.custom_install_dir.as_deref(), Some("shared"));
            assert_eq!(
                s.downloads
                    .get("acme/tool")
                    .unwrap()
                    .single_file_name
                    .as_deref(),
                Some("renamed")
            );
        })
    });
}
