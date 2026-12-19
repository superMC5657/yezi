//! Deferred and periodic cache maintenance owned by the Core runtime.

use crate::db::{self, Database};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tokio::{runtime::Handle, task::JoinHandle};
use yezi_net::{
    lifecycle::{CancellationToken, RuntimeTasks},
    RuntimeSignals,
};

const STARTUP_DELAY: Duration = Duration::from_secs(3);
const MAINTENANCE_PERIOD: Duration = Duration::from_secs(6 * 3600);

/// Wait off the UI thread and await each actual tracked blocking job before
/// scheduling the next. No burst of missed intervals after slow storage.
pub(super) fn spawn_periodic_maintenance(
    handle: &Handle,
    signals: &RuntimeSignals,
    work: impl Fn(bool) + Send + Sync + 'static,
) -> Option<JoinHandle<()>> {
    let tasks = Arc::clone(signals.tasks());
    let worker_handle = handle.clone();
    let worker_signals = signals.clone();
    let cancel = tasks.cancellation();
    let work = Arc::new(work);
    let first_due = tokio::time::Instant::now() + STARTUP_DELAY;
    tasks.clone().spawn_background(handle, async move {
        worker_signals
            .scope(async move {
                let mut first = true;
                let mut due = first_due;
                loop {
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep_until(due) => {}
                    }
                    let round = Arc::clone(&work);
                    let Some(job) =
                        tasks.spawn_blocking_background(&worker_handle, move || round(first))
                    else {
                        break;
                    };
                    if let Err(error) = job.await {
                        log::warn!(target: "app", "cache maintenance worker failed: {error}");
                    }
                    first = false;
                    let next = due + MAINTENANCE_PERIOD;
                    let now = tokio::time::Instant::now();
                    due = if now < next {
                        next
                    } else {
                        now + MAINTENANCE_PERIOD
                    };
                }
            })
            .await;
    })
}

fn report<T>(operation: &str, result: rusqlite::Result<T>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!(target: "app", "cache maintenance {operation} failed: {error}");
            None
        }
    }
}

pub(super) struct CacheMaintenance {
    pub context: Arc<yezi_catalog::CatalogContext>,
    pub db: std::sync::Weak<Mutex<Database>>,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub startup_time: SystemTime,
    pub tasks: Arc<RuntimeTasks>,
    pub cancel: CancellationToken,
}

impl CacheMaintenance {
    pub fn run(&self, first: bool) {
        let Some(db) = self.db.upgrade() else {
            return;
        };
        if self.cancel.is_cancelled() {
            return;
        }
        if let Ok(db) = db.lock() {
            let now = crate::now_secs();
            let _ = report("trends", db.prune_expired_trend_board_cache(now));
            let _ = report("starred feed", db.prune_starred_feed_cache(now));
            let _ = report(
                "bounded caches",
                db.prune_bounded_caches(
                    db::cache::API_ETAG_CACHE_MAX_ROWS,
                    db::cache::APP_DETAILS_CACHE_MAX_ROWS,
                ),
            );
            let _ = report(
                "icon cycles",
                db.prune_app_icon_cycles(db::icon_cycle::APP_ICON_CYCLES_MAX_ROWS),
            );
            let _ = report(
                "feed feedback",
                db.prune_expired_feed_feedback(now, db::affinity::FEED_FEEDBACK_TTL_SECS),
            );
            let _ = report(
                "terminal history",
                db.prune_terminal_history_tables(
                    db::lifecycle::UNINSTALL_HISTORY_MAX_ROWS,
                    db::lifecycle::TERMINAL_LIFECYCLE_MAX_ROWS,
                ),
            );
        }

        if self.cancel.is_cancelled() {
            return;
        }
        // Directory traversal/deletion are outside SQLite's short policy locks.
        let assets_dir = self.cache_dir.join("assets");
        crate::github::asset_fetch::prune_static_assets(&self.context, &assets_dir, |scanned| {
            db.lock()
                .ok()?
                .plan_asset_quota_lru(&assets_dir, scanned)
                .ok()
        });
        if self.cancel.is_cancelled() {
            return;
        }
        let cutoff = if first {
            self.startup_time
        } else {
            SystemTime::now()
        };
        crate::github::asset_fetch::prune_startup_dynamic_assets(
            &self.context,
            &self.cache_dir,
            cutoff,
        );

        if self.cancel.is_cancelled() {
            return;
        }
        let Some(_pruning) = self.tasks.try_icon_prune() else {
            return;
        };
        let Some(_sweep) = self.context.try_begin_icon_sweep() else {
            return;
        };
        let Some((limits, protected)) = db.lock().ok().and_then(|db| {
            let files = report("protected icons", db.protected_icon_cycle_files())?;
            Some((db::cache::asset_quota_limits(&db), files))
        }) else {
            return;
        };
        let scan_started_at = crate::now_secs();
        let inventory = match crate::icons::prune_icon_dir_with_inventory(
            &self.data_dir.join("icons"),
            limits,
            &protected,
        ) {
            Ok(files) => files,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    log::warn!(target: "app", "cache maintenance icon inventory incomplete: {error}");
                }
                return;
            }
        };
        if !self.cancel.is_cancelled() {
            if let Ok(db) = db.lock() {
                let _ = report(
                    "orphan icon metadata",
                    db.prune_orphan_icon_cache_meta_before(&inventory, scan_started_at),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{BootstrapOptions, CoreRuntime};
    use std::path::Path;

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
        let task = spawn_periodic_maintenance(&Handle::current(), &signals, move |_| {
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
        let entered_tx = Mutex::new(Some(entered_tx));
        let (release, wait) = std::sync::mpsc::channel();
        let wait = Mutex::new(wait);
        let executor_thread = std::thread::current().id();
        let task = spawn_periodic_maintenance(&Handle::current(), &signals, move |_| {
            entered_tx
                .lock()
                .unwrap()
                .take()
                .unwrap()
                .send(std::thread::current().id())
                .unwrap();
            wait.lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3))
                .unwrap();
        })
        .unwrap();
        let worker_thread = entered_rx.await.unwrap();
        assert_ne!(worker_thread, executor_thread);
        assert!(!task.is_finished());
        // This runs on the sole async thread while maintenance is held.
        assert_eq!(tokio::spawn(async { 42 }).await.unwrap(), 42);
        release.send(()).unwrap();
        signals.tasks().drain().await;
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn issue37_real_runtime_repeats_expired_rows() {
        let dir = tempfile::tempdir().unwrap();
        seed_trends(dir.path());
        let runtime = CoreRuntime::bootstrap(bootstrap_options(dir.path(), true)).unwrap();
        tokio::task::yield_now().await;
        tokio::time::advance(STARTUP_DELAY).await;
        let db_path = dir.path().join("yezi.db");
        let await_purge = |path: PathBuf, key: &'static str| async move {
            tokio::task::spawn_blocking(move || {
                let db = Database::open(path).unwrap();
                let mark = std::time::Instant::now();
                loop {
                    if !db
                        .record_exists("SELECT 1 FROM trend_board_cache WHERE cache_key=?1", [key])
                        .unwrap()
                    {
                        return true;
                    }
                    if mark.elapsed() >= Duration::from_secs(3) {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            })
            .await
            .unwrap()
        };
        assert!(
            await_purge(db_path.clone(), "expired-fixture").await,
            "first real maintenance never ran"
        );
        let expired_later = "expired-during-session";
        {
            let db = runtime.state.db().unwrap();
            db.save_trend_board_cache(expired_later, "weekly", "{}")
                .unwrap();
            db.exec_write(
                "UPDATE trend_board_cache SET cached_at=0 WHERE cache_key=?1",
                [expired_later],
            )
            .unwrap();
        }
        assert!(has_trends(&runtime, expired_later));
        // The first DB delete can precede the end of the blocking sweep. Tokio's
        // paused clock auto-advances only after that worker has returned.
        tokio::time::sleep(MAINTENANCE_PERIOD).await;
        let repeated = await_purge(db_path, expired_later).await;
        let at_exit = tokio::time::Instant::now();
        let drained = runtime.shutdown_within(Duration::from_millis(500)).await;
        assert!(drained, "managed timer delayed normal shutdown");
        assert!(runtime.signals.tasks().is_empty());
        eprintln!(
            "YEZI37 first_purged=true repeated_purged={repeated} drain_clock={:?}",
            at_exit.elapsed()
        );
        assert!(
            repeated,
            "expired during an open session must be pruned by the next real maintenance pass"
        );
        assert!(has_trends(&runtime, "fresh-fixture"));
    }

    #[tokio::test(start_paused = true)]
    async fn issue37_shutdown_does_not_wait_for_second_timer_or_skip_a_running_job() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = CoreRuntime::bootstrap(bootstrap_options(dir.path(), false)).unwrap();
        let (rounds, mut observations) = tokio::sync::mpsc::unbounded_channel();
        let (release, active_worker) = std::sync::mpsc::channel();
        let worker_gate = Mutex::new(active_worker);
        let timer =
            spawn_periodic_maintenance(&Handle::current(), &runtime.signals, move |first| {
                rounds.send(first).unwrap();
                worker_gate
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(3))
                    .unwrap();
            })
            .unwrap();
        tokio::task::yield_now().await;
        tokio::time::advance(STARTUP_DELAY - Duration::from_millis(1)).await;
        assert!(observations.try_recv().is_err(), "same 07 startup delay");
        tokio::time::advance(Duration::from_millis(1)).await;
        assert_eq!(observations.recv().await, Some(true));
        tokio::time::advance(MAINTENANCE_PERIOD * 2).await;
        assert!(
            observations.try_recv().is_err(),
            "cannot overlap an actual blocked pass"
        );
        release.send(()).unwrap();
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
        assert!(
            observations.try_recv().is_err(),
            "no backlog is started after overrun"
        );
        let suppressed_time = tokio::time::Instant::now();
        assert!(runtime.shutdown_within(Duration::from_millis(500)).await);
        assert_eq!(
            suppressed_time.elapsed(),
            Duration::ZERO,
            "shutdown must not advance the interval timer"
        );
        timer.await.unwrap();
        assert_eq!(observations.recv().await, None);
        assert!(runtime.signals.tasks().is_empty());
    }

    #[tokio::test]
    async fn issue37_icon_inventory_fail_closed_and_respects_live_guard_real_disk() {
        let dir = tempfile::tempdir().unwrap();
        let opts = bootstrap_options(dir.path(), false);
        let cache_dir = opts.cache_dir.clone().unwrap();
        let runtime = CoreRuntime::bootstrap(opts).unwrap();
        let icons = dir.path().join("icons");
        std::fs::write(&icons, b"not a directory; bytes must survive").unwrap();

        let orphan = "aaaaaaaaaaaaaaaa.svg";
        let pinned = "bbbbbbbbbbbbbbbb.svg";
        let evictable = "cccccccccccccccc.svg";
        {
            use rusqlite::params;
            let db = runtime.state.db().unwrap();
            for filename in [orphan, pinned, evictable] {
                db.exec_write(
                    "INSERT INTO icon_cache_meta VALUES (?1,'https://fixture.invalid/icon',1)",
                    params![filename],
                )
                .unwrap();
            }
            let mut row = db::AppIconCycle::new("owner/pinned", "owner", "pinned");
            row.pinned = true;
            row.cache_file = pinned.into();
            db.upsert_icon_cycle(&row).unwrap();
            db.set_setting("asset_cache_max_files", "1").unwrap();
        }
        let maintenance = CacheMaintenance {
            context: Arc::clone(&runtime.state.catalog.context),
            db: Arc::downgrade(&runtime.state.db),
            data_dir: dir.path().into(),
            cache_dir,
            startup_time: SystemTime::now(),
            tasks: Arc::clone(runtime.signals.tasks()),
            cancel: runtime.signals.tasks().cancellation(),
        };
        let has_meta = |key| {
            runtime
                .state
                .db()
                .unwrap()
                .get_icon_cache_record(key)
                .unwrap()
                .is_some()
        };
        maintenance.run(true);
        assert!(
            has_meta(orphan) && has_meta(evictable),
            "incomplete inventory cannot delete any metadata"
        );
        assert_eq!(
            std::fs::read(&icons).unwrap(),
            b"not a directory; bytes must survive"
        );
        std::fs::remove_file(&icons).unwrap();
        std::fs::create_dir(&icons).unwrap();
        for filename in [
            pinned,
            evictable,
            "user-note.txt",
            "live-write.svg.1-1.part",
        ] {
            std::fs::write(icons.join(filename), b"fixture").unwrap();
        }
        let guard = runtime.signals.tasks().try_icon_prune().unwrap();
        maintenance.run(false);
        assert!(
            has_meta(orphan) && icons.join(evictable).exists(),
            "other maintenance holds the directory guard"
        );
        drop(guard);
        maintenance.run(false);
        assert!(!has_meta(orphan));
        assert!(!has_meta(evictable));
        assert!(!icons.join(evictable).exists());
        assert!(has_meta(pinned) && icons.join(pinned).exists());
        assert!(icons.join("user-note.txt").exists());
        assert!(icons.join("live-write.svg.1-1.part").exists());
        assert!(runtime.shutdown_within(Duration::from_millis(500)).await);
        drop(runtime);

        let db = Database::open(dir.path().join("yezi.db")).unwrap();
        assert!(db.get_icon_cache_record(pinned).unwrap().is_some());
        assert!(db.get_icon_cache_record(orphan).unwrap().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn issue37_real_period_trims_default_caps_and_survives_core_restart() {
        let counts = |db: &Database| {
            (
                db.query_scalar_opt::<i64, _>("SELECT count(*) FROM app_icon_cycles", [])
                    .unwrap()
                    .unwrap(),
                db.query_scalar_opt::<i64, _>("SELECT count(*) FROM uninstall_history", [])
                    .unwrap()
                    .unwrap(),
                db.query_scalar_opt::<i64, _>("SELECT count(*) FROM lifecycle_operations", [])
                    .unwrap()
                    .unwrap(),
            )
        };
        const RESTART_FIXTURE: &str = "YEZI37_RESTART_FIXTURE";
        if let Some(dir) = std::env::var_os(RESTART_FIXTURE) {
            let restarted =
                CoreRuntime::bootstrap(bootstrap_options(Path::new(&dir), false)).unwrap();
            let db = restarted.state.db().unwrap();
            assert_eq!(counts(&db), (2000, 500, 501));
            assert!(db.get_icon_cycle("o/c1").unwrap().is_some());
            assert!(db
                .interrupted_operations()
                .unwrap()
                .iter()
                .any(|op| op.id == "committed"));
            eprintln!(
                "YEZI37 actual_restart_pid={} retained_favorite_and_recovery=true",
                std::process::id()
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("yezi.db");
        {
            let db = Database::open(&db_path).unwrap();
            db.exec_write("WITH RECURSIVE rows(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM rows WHERE n<2005)
                           INSERT INTO app_icon_cycles(app_id,owner,repo,updated_at) SELECT 'o/c'||n,'o','c'||n,n FROM rows",[]).unwrap();
            db.toggle_favorite("o/c1", false).unwrap();
            db.exec_write("WITH RECURSIVE rows(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM rows WHERE n<505)
                           INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status,created)
                           SELECT 'old'||n,'o/removed','old-instance',1,'uninstall','[{},null,null]','cancelled',n FROM rows",[]).unwrap();
            db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status,created)
                           VALUES('committed','o/live','live-instance',1,'single_upgrade','{}','committed',0)",[]).unwrap();
            db.exec_write(
                "INSERT INTO uninstall_history(id,kind,detail,created)
                           SELECT id,'operation',json_object('id',id,'status','cancelled'),created
                           FROM lifecycle_operations WHERE status='cancelled'",
                [],
            )
            .unwrap();
        }

        let runtime = CoreRuntime::bootstrap(bootstrap_options(dir.path(), true)).unwrap();
        assert_eq!(counts(&runtime.state.db().unwrap()), (2005, 505, 506));
        tokio::time::advance(STARTUP_DELAY).await;
        tokio::task::spawn_blocking(move || {
            let db = Database::open(db_path).unwrap();
            let mark = std::time::Instant::now();
            while counts(&db) != (2000, 500, 501) {
                assert!(
                    mark.elapsed() < Duration::from_secs(4),
                    "default limits were not reached"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        })
        .await
        .unwrap();
        let cutoff = crate::now_secs() - db::affinity::FEED_FEEDBACK_TTL_SECS;
        runtime
            .state
            .db()
            .unwrap()
            .upsert_feed_feedback("expired", db::FeedbackScope::App, cutoff)
            .unwrap();
        let still_present = || {
            runtime
                .state
                .db()
                .unwrap()
                .record_exists(
                    "SELECT 1 FROM user_feed_feedback WHERE target='expired'",
                    [],
                )
                .unwrap()
        };
        // Let the blocking sweep finish before stepping up to the exact timer boundary.
        let due = tokio::time::Instant::now() + MAINTENANCE_PERIOD;
        tokio::time::sleep(Duration::from_millis(1)).await;
        tokio::time::advance(due - tokio::time::Instant::now() - Duration::from_millis(1)).await;
        assert!(still_present(), "not before six hours");
        tokio::time::advance(Duration::from_millis(1)).await;
        let db_path = dir.path().join("yezi.db");
        tokio::task::spawn_blocking(move || {
            let db = Database::open(db_path).unwrap();
            let mark = std::time::Instant::now();
            while db
                .record_exists(
                    "SELECT 1 FROM user_feed_feedback WHERE target='expired'",
                    [],
                )
                .unwrap()
            {
                assert!(
                    mark.elapsed() < Duration::from_secs(4),
                    "second pass did not physically remove expired feedback"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        })
        .await
        .unwrap();
        assert!(runtime.shutdown_within(Duration::from_millis(500)).await);
        drop(runtime);

        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "runtime::startup_maintenance::tests::issue37_real_period_trims_default_caps_and_survives_core_restart", "--nocapture"])
            .env(RESTART_FIXTURE, dir.path())
            .output()
            .unwrap();
        let evidence = String::from_utf8_lossy(&child.stderr);
        assert!(child.status.success(), "{evidence}");
        assert!(
            evidence.contains("retained_favorite_and_recovery=true"),
            "{evidence}"
        );
        assert!(!evidence.contains(&format!("actual_restart_pid={} ", std::process::id())));
        eprintln!(
            "YEZI37 default_counts=(2005,505,506)->(2000,500,501) original_pid={} {evidence}",
            std::process::id()
        );
    }
}
