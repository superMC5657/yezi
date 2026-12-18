//! One deferred cache-maintenance pass per enabled Core runtime.

use crate::db::{self, Database};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tokio::{runtime::Handle, task::JoinHandle};
use yezi_net::{lifecycle::RuntimeTasks, RuntimeSignals};

const STARTUP_DELAY: Duration = Duration::from_secs(3);

/// Wait on the executor, then move synchronous work to the blocking pool.
/// Check shutdown again on admission, since the blocking pool may be busy.
pub(super) fn spawn_after_startup(
    handle: &Handle,
    signals: &RuntimeSignals,
    work: impl FnOnce() + Send + 'static,
) -> Option<JoinHandle<()>> {
    let tasks = signals.tasks().clone();
    let worker_handle = handle.clone();
    let worker_signals = signals.clone();
    tasks.clone().spawn_background(handle, async move {
        worker_signals
            .scope(async move {
                tokio::time::sleep(STARTUP_DELAY).await;
                if let Some(job) = tasks.spawn_blocking_background(&worker_handle, work) {
                    if let Err(error) = job.await {
                        log::warn!(target: "app", "startup cache maintenance failed: {error}");
                    }
                }
            })
            .await;
    })
}

/// Snapshot database policy under a short lock. Directory traversal and
/// deletion run without SQLite's mutex, including under slow storage.
pub(super) fn run_startup_cache_maintenance(
    context: &yezi_catalog::CatalogContext,
    db: &Mutex<Database>,
    data_dir: &Path,
    cache_dir: &Path,
    startup_time: SystemTime,
    tasks: &RuntimeTasks,
) {
    let icon_limits = db.lock().ok().map(|db| {
        let now = crate::now_secs();
        let _ = db.prune_expired_trend_board_cache(now);
        let _ = db.prune_starred_feed_cache(now);
        let _ = db.prune_bounded_caches(
            db::cache::API_ETAG_CACHE_MAX_ROWS,
            db::cache::APP_DETAILS_CACHE_MAX_ROWS,
        );
        db::cache::asset_quota_limits(&db)
    });
    let assets_dir = cache_dir.join("assets");
    crate::github::asset_fetch::prune_static_assets(context, &assets_dir, |scanned| {
        db.lock()
            .ok()?
            .plan_asset_quota_lru(&assets_dir, scanned)
            .ok()
    });
    crate::github::asset_fetch::prune_startup_dynamic_assets(context, cache_dir, startup_time);
    if let (Some(limits), Some(_pruning)) = (icon_limits, tasks.try_icon_prune()) {
        crate::icons::prune_icon_dir(&data_dir.join("icons"), limits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{BootstrapOptions, CoreRuntime};
    use std::sync::Arc;

    fn bootstrap_options(root: &Path, background_tasks: bool) -> BootstrapOptions {
        let mut opts = BootstrapOptions::new(Handle::current());
        opts.data_dir = Some(root.to_owned());
        opts.cache_dir = Some(root.join("runtime-cache"));
        opts.background_tasks = background_tasks;
        opts.register_protocol = false;
        opts.init_logger = false;
        opts
    }

    fn seed_leftover(cache_dir: &Path) -> std::path::PathBuf {
        let path = cache_dir.join("assets-dynamic").join("old.svg");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"<svg/>").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();
        path
    }

    fn seed_trends(root: &Path) {
        let db = Database::open(root.join("yezi.db")).unwrap();
        db.save_trend_board_cache("expired-fixture", "weekly", "{}")
            .unwrap();
        db.exec_write(
            "UPDATE trend_board_cache SET cached_at=0 WHERE cache_key=?1",
            ["expired-fixture"],
        )
        .unwrap();
        db.save_trend_board_cache("fresh-fixture", "weekly", "{}")
            .unwrap();
    }

    fn has_trends(runtime: &CoreRuntime, key: &str) -> bool {
        runtime
            .state
            .db()
            .unwrap()
            .record_exists("SELECT 1 FROM trend_board_cache WHERE cache_key=?1", [key])
            .unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn enabled_bootstrap_defers_real_cleanup_and_keeps_new_badges() {
        let dir = tempfile::tempdir().unwrap();
        let opts = bootstrap_options(dir.path(), true);
        let old = seed_leftover(opts.cache_dir.as_ref().unwrap());
        seed_trends(dir.path());
        let runtime = CoreRuntime::bootstrap(opts).unwrap();

        assert!(old.exists());
        assert!(has_trends(&runtime, "expired-fixture"));
        let fresh = old.with_file_name("from-the-first-view.svg");
        std::fs::write(&fresh, b"<svg>first view</svg>").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&fresh)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(1))
            .unwrap();

        tokio::task::yield_now().await;
        tokio::time::advance(STARTUP_DELAY - Duration::from_millis(1)).await;
        assert!(old.exists(), "old cache survives until the startup delay");
        assert!(has_trends(&runtime, "expired-fixture"));
        tokio::time::advance(Duration::from_millis(1)).await;

        // A wall-time barrier only waits for the blocking filesystem work;
        // the maintenance delay above is controlled by Tokio's paused clock.
        tokio::task::spawn_blocking(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while old.exists() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "maintenance never ran"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        })
        .await
        .unwrap();
        assert!(!has_trends(&runtime, "expired-fixture"));
        assert!(has_trends(&runtime, "fresh-fixture"));
        assert_eq!(std::fs::read(fresh).unwrap(), b"<svg>first view</svg>");
    }

    #[tokio::test(start_paused = true)]
    async fn disabled_bootstrap_never_starts_cache_maintenance() {
        let dir = tempfile::tempdir().unwrap();
        let opts = bootstrap_options(dir.path(), false);
        let old = seed_leftover(opts.cache_dir.as_ref().unwrap());
        seed_trends(dir.path());
        let runtime = CoreRuntime::bootstrap(opts).unwrap();

        assert!(old.exists());
        assert!(has_trends(&runtime, "expired-fixture"));
        tokio::time::advance(STARTUP_DELAY * 2).await;
        tokio::task::yield_now().await;
        assert!(old.exists());
        assert!(has_trends(&runtime, "expired-fixture"));
    }

    #[tokio::test(start_paused = true)]
    async fn dropping_runtime_cancels_waiting_maintenance() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = CoreRuntime::bootstrap(bootstrap_options(dir.path(), false)).unwrap();
        let signals = runtime.signals.clone();
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marker = Arc::clone(&ran);
        let task = spawn_after_startup(&Handle::current(), &signals, move || {
            marker.store(true, std::sync::atomic::Ordering::SeqCst);
        })
        .unwrap();
        tokio::task::yield_now().await;
        drop(runtime);
        // No advance is needed: runtime drop cancels the managed timer.
        task.await.unwrap();
        assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test(start_paused = true)]
    async fn slow_maintenance_does_not_block_the_async_executor() {
        use tokio::sync::oneshot;
        let signals = RuntimeSignals::with_hub(Arc::new(crate::events::EventHub::default()));
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let executor_thread = std::thread::current().id();
        let task = spawn_after_startup(&Handle::current(), &signals, move || {
            entered_tx.send(std::thread::current().id()).unwrap();
            wait.recv_timeout(Duration::from_secs(3)).unwrap();
        })
        .unwrap();
        let worker_thread = entered_rx.await.unwrap();
        assert_ne!(worker_thread, executor_thread);
        assert!(!task.is_finished());
        // This runs on the sole async thread while maintenance is held.
        assert_eq!(tokio::spawn(async { 42 }).await.unwrap(), 42);
        release.send(()).unwrap();
        task.await.unwrap();
    }
}
