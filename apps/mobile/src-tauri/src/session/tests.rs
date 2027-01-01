use super::*;
use serde_json::{json, to_value};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};
use yezi_core::events::EventHub;

impl Session {
    pub(super) async fn open<D: Into<Directories> + Send + 'static>(
        &self,
        paths: impl FnOnce() -> Reply<D> + Send + 'static,
        catalog_changed: impl Fn() + Send + 'static,
    ) -> Reply<Arc<CoreRuntime>> {
        self.open_observed(paths, move |change| {
            if change == Change::Catalog {
                catalog_changed();
            }
        })
        .await
    }
}

pub(super) fn sandbox(dir: &Path) -> impl FnOnce() -> Reply<(PathBuf, PathBuf)> + 'static {
    let root = dir.to_owned();
    move || Ok((root.clone(), root.join("cache")))
}

#[test]
fn refresh_reason_is_a_single_known_ipc_value() {
    use serde_json::from_value;
    assert!(matches!(from_value(json!("startup")), Ok(Refresh::Startup)));
    assert!(matches!(from_value(json!("manual")), Ok(Refresh::Manual)));
    assert!(matches!(
        from_value(json!("documents")),
        Ok(Refresh::Documents)
    ));
    assert!(matches!(
        from_value(json!("reconnect")),
        Ok(Refresh::Reconnect)
    ));
    assert!(from_value::<Refresh>(json!("other")).is_err());
    assert!(from_value::<Refresh>(json!(true)).is_err());
}

#[test]
fn unknown_is_omitted_and_an_authoritative_empty_list_is_preserved() {
    let mut projection = Snapshot {
        capabilities: Platform::Android.without_installs(),
        generation: 1,
        startup_catalog_sync_token: None,
        apps: None,
        appearance: None,
        host_quotas: None,
    };
    assert_eq!(
        to_value(&projection).unwrap(),
        json!({"capabilities":Platform::Android.without_installs(),"generation":1})
    );
    projection.apps = Some(vec![]);
    projection.host_quotas = Some(vec![]);
    assert_eq!(
        to_value(projection).unwrap(),
        json!({"capabilities":Platform::Android.without_installs(),"generation":1,"apps":[],"host_quotas":[]})
    );
}

#[tokio::test]
async fn failed_path_resolution_can_retry_and_cache_loss_preserves_private_database() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    assert!(matches!(
        session.open::<Directories>(|| Err(NO_STORAGE), || {}).await,
        Err(NO_STORAGE)
    ));
    assert!(matches!(
        session.open(sandbox(Path::new("relative")), || {}).await,
        Err(NO_STORAGE)
    ));
    let core = session.open(sandbox(dir.path()), || {}).await.unwrap();
    let first = snapshot(&core).await.unwrap();
    let rows = first.apps.as_ref().unwrap();
    assert!(!rows.is_empty() && rows.len() <= PREVIEW_SIZE);
    let seed = core.catalog().search_apps("", None, None).await.unwrap();
    for row in rows {
        let item = &seed.iter().find(|x| x.core.id == row.id).unwrap().core;
        assert!(item.platforms.iter().any(|p| p == "android"));
        assert_eq!(item.source.as_deref(), Some(row.source.as_str()));
        assert_eq!(item.name, row.name);
    }
    let id = &rows[0].id;
    assert!(core.social().add_favorite(id).unwrap());
    assert_eq!(core.paths.data_dir, dir.path().join("files/yezi"));
    assert_eq!(core.paths.log_dir, core.paths.data_dir.join("logs"));
    let cache = dir.path().join("cache/yezi");
    assert_eq!(core.paths.cache_dir, cache);
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join("fixture"), b"cached").unwrap();
    assert!(session.shutdown().await);
    drop(core);
    std::fs::remove_dir_all(&cache).unwrap();
    assert!(dir.path().join("files/yezi/yezi.db").is_file());
    let reopened = Session::default();
    let core = reopened.open(sandbox(dir.path()), || {}).await.unwrap();
    assert_eq!(core.social().get_favorites().unwrap(), [id.as_str()]);
    assert!(snapshot(&core)
        .await
        .unwrap()
        .apps
        .unwrap()
        .iter()
        .any(|app| &app.id == id));
    assert!(reopened.shutdown().await);
}

#[tokio::test]
async fn concurrent_webviews_share_one_observer_and_exit_stops_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    let (tx, mut received) = mpsc::unbounded_channel();
    let open = || {
        let sender = tx.clone();
        session.open(sandbox(dir.path()), move || sender.send(()).unwrap())
    };
    let (a, b) = tokio::join!(open(), open());
    drop(tx);
    let core = a.unwrap();
    assert!(Arc::ptr_eq(&core, &b.unwrap()));
    let first = snapshot(&core).await.unwrap();
    assert!(snapshot(&core).await.unwrap().generation > first.generation);
    core.events.emit(CoreEvent::AffinityUpdated);
    core.events.emit(CoreEvent::CatalogSynced);
    assert_eq!(
        timeout(Duration::from_secs(3), received.recv())
            .await
            .unwrap(),
        Some(())
    );
    assert!(session.shutdown().await);
    core.events.emit(CoreEvent::CatalogSynced);
    assert_eq!(
        received.try_recv(),
        Err(mpsc::error::TryRecvError::Disconnected)
    );
    assert!(matches!(
        session.open(sandbox(dir.path()), || {}).await,
        Err(STOPPED)
    ));
}

#[tokio::test]
async fn a_stalled_native_path_callback_cannot_initialize_after_retry() {
    let session = Session::default();
    let original = tempfile::tempdir().unwrap();
    let paths = sandbox(original.path());
    let (release, pending) = oneshot::channel();
    let (started, ready) = oneshot::channel();
    tokio::time::pause();
    let (result, _) = tokio::join!(
        session.open(
            move || {
                started.send(()).unwrap();
                pending.blocking_recv().unwrap();
                paths()
            },
            || {}
        ),
        async {
            ready.await.unwrap();
            tokio::time::advance(Duration::from_secs(4)).await;
        }
    );
    tokio::time::resume();
    assert!(matches!(result, Err(NO_STORAGE)));
    let retry = tempfile::tempdir().unwrap();
    let active = session.open(sandbox(retry.path()), || {}).await.unwrap();
    release.send(()).unwrap();
    assert!(Arc::ptr_eq(
        &active,
        &session.open(sandbox(original.path()), || {}).await.unwrap()
    ));
    assert!(session.shutdown().await);
    assert!(!original.path().join("files").exists());
}

#[tokio::test]
async fn a_lagged_stream_invalidates_once_before_continuing_live() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    let core = session.open(sandbox(dir.path()), || {}).await.unwrap();
    let bus = EventHub::new(1);
    let stream = CoreEventStream::from_hub(core.clone(), &bus);
    bus.emit(CoreEvent::CatalogSynced);
    bus.emit(CoreEvent::AffinityUpdated);
    let (tx, mut rx) = mpsc::unbounded_channel();
    assert!(core.spawn_observer(observe(
        stream,
        move |change| tx.send(change).unwrap(),
        session.network.changed.clone()
    )));
    for expected in [Change::Account, Change::Catalog] {
        assert_eq!(
            timeout(Duration::from_secs(3), rx.recv()).await.unwrap(),
            Some(expected)
        );
    }
    bus.emit(CoreEvent::CatalogSynced);
    assert_eq!(
        timeout(Duration::from_secs(3), rx.recv()).await.unwrap(),
        Some(Change::Catalog)
    );
    assert!(session.shutdown().await);
    assert_eq!(rx.try_recv(), Err(mpsc::error::TryRecvError::Disconnected));
}

fn response(failed: bool) -> SyncCatalogResult {
    SyncCatalogResult {
        updated: !failed,
        all_failed: failed,
        failed_sources: usize::from(failed),
        failures: vec![],
        graduated: vec![],
        count: 0,
        message: String::new(),
    }
}

#[tokio::test]
async fn reloads_share_receipts_and_reconnect_only_retries_failure() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    let notified = Arc::new(AtomicUsize::new(0));
    let count = notified.clone();
    let core = session
        .open(sandbox(dir.path()), move || {
            count.fetch_add(1, Ordering::Relaxed);
        })
        .await
        .unwrap();
    let (late, pending) = oneshot::channel();
    let limit = Duration::from_millis(50);
    let duplicate = |_, _| async { panic!("unexpected second request") };
    let (first, second, reconnect) = tokio::join!(
        biased;
        session.refresh(Refresh::Startup, limit, |_, _| async move { Ok(pending.await.unwrap()) }),
        session.refresh(Refresh::Manual, limit, duplicate),
        session.refresh(Refresh::Reconnect, limit, duplicate)
    );
    let first = first.unwrap_err();
    assert_eq!(first, "refresh_timeout");
    assert_eq!(second.unwrap_err(), first);
    assert_eq!(reconnect.unwrap_err(), first);
    assert_eq!(
        session
            .refresh(Refresh::Startup, limit, duplicate)
            .await
            .unwrap_err(),
        first
    );
    assert!(!snapshot(&core).await.unwrap().apps.unwrap().is_empty());
    assert!(
        session
            .refresh(Refresh::Manual, limit, |_, _| async { Ok(response(true)) })
            .await
            .unwrap()
            .result
            .all_failed
    );
    session
        .refresh(Refresh::Reconnect, limit, |core, _| async move {
            core.catalog().notify_catalog_synced(true);
            Ok(response(false))
        })
        .await
        .unwrap();
    assert!(late.send(response(false)).is_err());
    session
        .refresh(Refresh::Startup, limit, duplicate)
        .await
        .unwrap();
    session
        .refresh(Refresh::Reconnect, limit, duplicate)
        .await
        .unwrap();
    timeout(Duration::from_secs(3), async {
        while notified.load(Ordering::Relaxed) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(session.shutdown().await);
    assert_eq!(notified.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn queued_refresh_never_fetches_a_new_document_under_an_old_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    let core = session.open(sandbox(dir.path()), || {}).await.unwrap();
    let revision = core.catalog().catalog_sources().unwrap().revision;
    let deadline = Duration::from_secs(3);
    let (scheduled, ready) = oneshot::channel();
    let (commit, committed) = oneshot::channel();
    let (old, saved) = tokio::join!(
        session.refresh(Refresh::Documents, deadline, |core, expected| async move {
            scheduled.send(expected).unwrap();
            committed.await.unwrap();
            core.catalog()
                .sync_with_documents(expected, false, true, &|_| {
                    panic!("the queued request must not read the new document")
                })
                .await
        }),
        async {
            assert_eq!(ready.await.unwrap(), revision);
            let key = format!("document:{}", "a".repeat(64));
            let saved = core
                .catalog()
                .save_document_sources(revision, vec![key], true)
                .unwrap();
            commit.send(()).unwrap();
            saved
        }
    );
    assert_eq!(old.unwrap_err(), "refresh_failed");
    let fresh = session
        .refresh(Refresh::Documents, deadline, |core, expected| async move {
            core.catalog()
                .sync_with_documents(expected, true, true, &|_| {
                    Box::pin(async { Some(b"[]".to_vec()) })
                })
                .await
        })
        .await
        .unwrap();
    assert_eq!(fresh.source_revision, saved.revision);
    assert!(fresh.result.updated && !fresh.result.all_failed);
    assert!(session.shutdown().await);
}

#[tokio::test]
async fn reconnect_and_reloaded_webviews_never_join_a_pending_documents_only_read() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    session.open(sandbox(dir.path()), || {}).await.unwrap();
    let deadline = Duration::from_secs(3);
    let (start, started) = oneshot::channel();
    let (finish, pending) = oneshot::channel();
    let (local, online) = tokio::join!(
        session.refresh(Refresh::Documents, deadline, |_, _| async move {
            start.send(()).unwrap();
            Ok(pending.await.unwrap())
        }),
        async {
            started.await.unwrap();
            let online = session
                .refresh(Refresh::Reconnect, deadline, |_, _| async {
                    Ok(response(false))
                })
                .await
                .unwrap();
            finish.send(response(true)).unwrap();
            online
        }
    );
    let local = local.unwrap();
    assert!(local.documents_only && local.result.all_failed);
    assert!(!online.documents_only && !online.result.all_failed);
    for reason in [Refresh::Startup, Refresh::Reconnect] {
        let reused = session
            .refresh(reason, deadline, |_, _| async { panic!("already synced") })
            .await
            .unwrap();
        assert!(!reused.documents_only && !reused.result.all_failed);
    }
    assert!(session.shutdown().await);
}

#[tokio::test]
async fn recreating_a_webview_keeps_the_attempt_and_shutdown_cancels_it() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    session.open(sandbox(dir.path()), || {}).await.unwrap();
    let (started, ready) = oneshot::channel();
    let (finish, pending) = oneshot::channel();
    let deadline = Duration::from_secs(10);
    tokio::select! {
        _ = session.refresh(Refresh::Startup, deadline, |_, _| async move {
            started.send(()).unwrap();
            Ok(pending.await.unwrap())
        }) => panic!("first view disappeared before completion"),
        _ = ready => {}
    }
    let (receipt, drained) = tokio::join!(
        biased;
        session.refresh(Refresh::Startup, deadline, |_, _| async { panic!("cannot start a second request") }),
        session.shutdown(),
    );
    assert!(drained);
    assert_eq!(receipt.unwrap_err(), STOPPED);
    assert!(finish.send(response(false)).is_err());
}

#[tokio::test]
async fn each_unwritable_private_directory_aborts_before_database_creation() {
    for which in ["data", "cache", "logs"] {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join(which);
        std::fs::write(&blocked, b"keep").unwrap();
        let paths = Directories {
            data: dir.path().join("data"),
            cache: dir.path().join("cache"),
            logs: dir.path().join("logs"),
        };
        let session = Session::default();
        assert!(matches!(
            session.open(move || Ok(paths), || {}).await,
            Err("startup_failed")
        ));
        assert!(session.running().await.is_err());
        #[cfg(not(target_os = "android"))]
        assert!(matches!(
            account::mobile_account(&session, yezi_core::services::AccountRequest::Read).await,
            Err(STOPPED)
        ));
        assert_eq!(std::fs::read(&blocked).unwrap(), b"keep");
        assert!(!dir.path().join("data/yezi.db").exists());
        assert!(session.shutdown().await);
    }
}

#[tokio::test]
async fn shutdown_during_a_platform_read_discards_the_reply_and_cannot_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    session.open(sandbox(dir.path()), || {}).await.unwrap();
    let (started, ready) = oneshot::channel();
    let (finish, pending) = oneshot::channel();
    let (result, ()) = tokio::join!(
        session.startup(async {
            started.send(()).unwrap();
            pending.await.unwrap();
            Err("unavailable")
        }),
        async {
            ready.await.unwrap();
            assert!(session.shutdown().await);
            finish.send(()).unwrap();
        }
    );
    assert!(matches!(result, Err(STOPPED)));
    assert!(matches!(
        session.open(sandbox(dir.path()), || {}).await,
        Err(STOPPED)
    ));
}
