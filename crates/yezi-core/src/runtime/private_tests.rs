use super::*;
use crate::event_stream::{BridgedEvent, CoreEventStream};

fn options(root: &std::path::Path) -> BootstrapOptions {
    let mut opts = BootstrapOptions::isolated(root);
    opts.data_dir = Some(root.join("data"));
    opts
}

fn open(opts: BootstrapOptions) -> Result<Arc<CoreRuntime>, BootstrapError> {
    CoreRuntime::bootstrap_prepared(CoreRuntime::prepare_private(opts)?)
}

#[tokio::test]
async fn private_directories_never_fall_back_and_failed_initialization_can_retry() {
    let root = tempfile::tempdir().unwrap();
    let blocker = root.path().join("file");
    std::fs::write(&blocker, b"keep").unwrap();
    for kind in ["data", "cache", "log"] {
        for bad in [
            None,
            Some(PathBuf::new()),
            Some("relative".into()),
            Some(blocker.clone()),
        ] {
            let mut opts = options(root.path());
            match kind {
                "data" => opts.data_dir = bad,
                "cache" => opts.cache_dir = bad,
                _ => opts.log_dir = bad,
            }
            assert!(
                matches!(open(opts), Err(BootstrapError::Directory {kind: rejected,..}) if rejected == kind)
            );
        }
    }
    assert_eq!(std::fs::read(&blocker).unwrap(), b"keep");
    let db = root.path().join("data/yezi.db");
    assert!(!db.exists());
    std::fs::create_dir(&db).unwrap();
    assert!(
        matches!(open(options(root.path())), Err(BootstrapError::DatabaseOpen {path,..}) if path == db)
    );
    std::fs::remove_dir(&db).unwrap();
    let core = open(options(root.path())).unwrap();
    assert!(db.is_file());
    assert!(core.shutdown().await);
}

#[cfg(windows)]
#[tokio::test]
async fn private_paths_reject_existing_directories_without_file_creation_rights() {
    let root = tempfile::tempdir().unwrap();
    let opts = options(root.path());
    let paths = private_paths(&opts).unwrap();
    for (kind, path) in [
        ("data", paths.data_dir),
        ("cache", paths.cache_dir),
        ("log", paths.log_dir),
    ] {
        // WD 只禁止在这个空夹具目录创建文件，保留遍历和移除目录的权限。
        let acl = |action, rule| {
            let output = std::process::Command::new("icacls.exe")
                .arg(&path)
                .args([action, rule])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        acl("/deny", "*S-1-1-0:(WD)");
        let denied = std::fs::File::create(path.join("probe"));
        let result = private_paths(&opts);
        acl("/remove:d", "*S-1-1-0");
        assert_eq!(
            denied.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(
            matches!(result, Err(BootstrapError::Directory {kind: rejected, path: failed, ..})
            if rejected == kind && failed == path)
        );
        private_paths(&opts).unwrap();
    }
    let core = open(opts).unwrap();
    assert!(core.shutdown().await);
}

#[tokio::test]
async fn seed_and_favorites_survive_cache_loss_and_repeated_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("cache");
    let id = "localsend/localsend";
    for first in [true, false] {
        let core = open(options(root.path())).unwrap();
        assert_eq!(core.paths.log_dir, root.path().join("logs"));
        assert_eq!(core.paths.cache_dir, cache);
        assert!(cache.is_dir());
        let snapshot = core.startup_snapshot(None).await.unwrap();
        assert_eq!(
            snapshot.favorites.unwrap(),
            if first { vec![] } else { vec![id] }
        );
        let rows = core
            .catalog()
            .search_apps("LocalSend", None, None)
            .await
            .unwrap();
        assert!(rows.iter().any(|app| app.core.id == id));
        let details = core
            .detail()
            .get_cached_app_details_batch(vec![id.into()])
            .await
            .unwrap();
        assert_eq!(details[0].as_ref().unwrap().core.id, id);
        assert_eq!(core.social().add_favorite(id).unwrap(), first);
        assert_eq!(core.social().get_favorites().unwrap(), [id]);
        assert!(core.shutdown().await);
        assert!(core.shutdown().await);
        drop(core);
        std::fs::remove_dir_all(&cache).unwrap();
    }
}

#[tokio::test]
async fn private_runtime_recovers_signals_and_cancels_a_queued_catalog_sync() {
    let root = tempfile::tempdir().unwrap();
    let core = open(options(root.path())).unwrap();
    let mut stream = CoreEventStream::new(core.clone());
    let marker = &core.state.startup_catalog_synced;
    marker.mark();
    let stale = core.startup_catalog_sync_token().unwrap();
    core.events.emit(CoreEvent::CatalogSynced);
    for _ in 0..EventHub::DEFAULT_CAPACITY {
        core.notify_affinity_updated();
    }
    marker.mark();
    assert!(!core.acknowledge_startup_catalog_sync(stale));
    let Some(BridgedEvent::Resync {
        skipped,
        missed_signals,
        snapshot,
    }) = stream.next(|_| {}).await
    else {
        panic!("lagged subscription must recover")
    };
    assert_eq!(skipped, 1);
    assert!(matches!(
        missed_signals.as_slice(),
        [CoreEvent::AffinityUpdated, CoreEvent::CatalogSynced]
    ));
    assert!(snapshot.host_quotas.is_some());
    assert!(stream.try_event().is_none());
    let pending = core
        .startup_snapshot(None)
        .await
        .unwrap()
        .startup_catalog_sync_token
        .unwrap();
    assert!(core.acknowledge_startup_catalog_sync(pending));

    // Hold the actual synchronization lock before polling so no request reaches a server.
    let lock = core.state.sync_lock.lock().await;
    let catalog = core.catalog();
    let (started, ready) = tokio::sync::oneshot::channel();
    let (finished, receipt) = tokio::sync::oneshot::channel();
    assert!(core.spawn_observer(async move {
        let request = catalog.sync_catalog(true);
        tokio::pin!(request);
        assert!(futures_util::poll!(&mut request).is_pending());
        started.send(()).unwrap();
        let _ = finished.send(request.await);
    }));
    ready.await.unwrap();
    assert!(core.shutdown().await);
    drop(lock);
    assert!(receipt.await.is_err());
    assert!(core.signals.tasks().is_empty());
    assert!(core.admit_durable().is_err());
    assert!(stream.try_event().is_none());
}

#[cfg(yezi_desktop)]
#[path = "../../../../tests/fixtures/fresh_process.rs"]
mod fresh_process;

#[cfg(yezi_desktop)]
#[tokio::test]
async fn private_logger_reopens_after_failed_bootstrap_and_shutdown() {
    if fresh_process::rerun_in_fresh_process(
        "runtime::private_tests::private_logger_reopens_after_failed_bootstrap_and_shutdown",
    ) {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let mut opts = options(root.path());
    opts.init_logger = true;
    let db = root.path().join("data/yezi.db");
    std::fs::create_dir_all(&db).unwrap();
    assert!(matches!(
        open(opts.clone()),
        Err(BootstrapError::DatabaseOpen { .. })
    ));
    assert!(!root.path().join("logs/yezi.log").exists());
    std::fs::remove_dir(&db).unwrap();
    let first = root.path().join("first/yezi.log");
    opts.log_dir = Some(root.path().join("first"));
    std::fs::create_dir_all(&first).unwrap();
    assert!(matches!(
        open(opts.clone()),
        Err(BootstrapError::Directory { kind: "log", .. })
    ));
    std::fs::remove_dir(&first).unwrap();
    let core = open(opts.clone()).unwrap();
    log::error!("first-private-log");
    assert!(core.shutdown().await);
    drop(core);
    opts.log_dir = Some(root.path().join("second"));
    let core = open(opts).unwrap();
    log::error!("second-private-log");
    assert!(core.shutdown().await);
    drop(core);
    let a = std::fs::read_to_string(first).unwrap();
    let b = std::fs::read_to_string(root.path().join("second/yezi.log")).unwrap();
    assert!(a.contains("first-private-log") && !a.contains("second-private-log"));
    assert!(b.contains("second-private-log") && !b.contains("first-private-log"));
}
