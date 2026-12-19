//! Evaluation only. Run from the frozen source archive via run.sh; nothing links this into the app.

use rusqlite::{Connection, OpenFlags, Result as SqlResult};
use serde_json::json;
use std::any::Any;
use std::hint::black_box;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, Notify};
use yezi_db::{catalog::StoredCatalogSnapshot, Database, RepoCardUpsert};
use yezi_model::{models::InstalledApp, CatalogItem};

const WAVES: usize = 128;
const PERIOD: Duration = Duration::from_millis(12);
const CAPACITY: usize = 32;
const PREFS: [&str; 6] = [
    yezi_db::UI_PREF_PLATFORM_FILTER,
    "ui.platform_filter.selected",
    yezi_db::UI_PREF_RECENT_VIEWS_MASK,
    yezi_db::UI_PREF_TRENDS_OPTS,
    yezi_db::UI_PREF_STARRED_OPTS,
    yezi_db::UI_PREF_PENDING_SECTIONS,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    Lock,
    Serial,
    Pool,
}
impl Variant {
    fn parse(s: &str) -> Self {
        match s {
            "lock" => Self::Lock,
            "serial" => Self::Serial,
            "pool" => Self::Pool,
            _ => panic!("unknown variant: {s}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Independent,
    AuthorityRead,
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Error {
    Full,
    Closed,
    Faulted,
    Panicked,
    Sql,
}

struct Timing {
    ready: Instant,
    start: Instant,
    done: Instant,
}

type Answer = (Result<Box<dyn Any + Send>, Error>, Timing);
type Action = Box<dyn FnOnce(&Database) -> SqlResult<Box<dyn Any + Send>> + Send>;

struct Permit {
    in_flight: Arc<AtomicUsize>,
    idle: Arc<Notify>,
}
impl Drop for Permit {
    fn drop(&mut self) {
        if self.in_flight.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.idle.notify_one();
        }
    }
}

struct Work {
    ready: Instant,
    route: Route,
    action: Action,
    reply: oneshot::Sender<Answer>,
    permit: Permit,
}

impl Work {
    fn apply(self, db: &Database, cancel_reads: bool, faulted: &AtomicBool) {
        if cancel_reads && self.route != Route::Write && self.reply.is_closed() {
            return;
        }
        let start = Instant::now();
        let result = if faulted.load(Ordering::Acquire) {
            Err(Error::Faulted)
        } else {
            match catch_unwind(AssertUnwindSafe(|| (self.action)(db))) {
                Ok(Ok(value)) => Ok(value),
                Ok(Err(err)) => {
                    assert!(
                        db.conn().is_autocommit(),
                        "SQL error left a live transaction"
                    );
                    if !matches!(err, rusqlite::Error::InvalidQuery) {
                        eprintln!("DAO returned {err}");
                    }
                    Err(Error::Sql)
                }
                Err(_) => {
                    if !db.conn().is_autocommit() {
                        // Do not serve rows or connection-local Inventory from a torn transaction.
                        // This control is deliberately NOT a production panic recovery mechanism.
                        faulted.store(true, Ordering::Release);
                    }
                    Err(Error::Panicked)
                }
            }
        };
        let done = Instant::now();
        // An observed acknowledgement leaves room for a following enqueue.
        drop(self.permit);
        let _ = self.reply.send((
            result,
            Timing {
                ready: self.ready,
                start,
                done,
            },
        ));
    }

    fn reject(self, result: Error) {
        let now = Instant::now();
        drop(self.permit);
        let _ = self.reply.send((
            Err(result),
            Timing {
                ready: self.ready,
                start: now,
                done: now,
            },
        ));
    }
}

struct Ticket<T>(oneshot::Receiver<Answer>, std::marker::PhantomData<T>);
impl<T: Send + 'static> Ticket<T> {
    fn receive(self) -> (Result<T, Error>, Timing) {
        let (result, timing) = self.0.blocking_recv().expect("worker failed to answer");
        (result.map(|value| *value.downcast::<T>().unwrap()), timing)
    }
}

struct Engine {
    backend: Backend,
    capacity: usize,
    in_flight: Arc<AtomicUsize>,
    idle: Arc<Notify>,
    faulted: Arc<AtomicBool>,
    closed: bool,
}

enum Backend {
    Lock {
        runtime: Option<tokio::runtime::Runtime>,
        db: Option<Arc<Mutex<Database>>>,
    },
    Actors {
        senders: Vec<mpsc::Sender<Work>>,
        threads: Vec<JoinHandle<()>>,
        next: AtomicUsize,
    },
}

impl Engine {
    fn new(variant: Variant, authority: Database, readers: Vec<Database>, capacity: usize) -> Self {
        let faulted = Arc::new(AtomicBool::new(false));
        let backend = if variant == Variant::Lock {
            Backend::Lock {
                runtime: Some(
                    tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .build()
                        .unwrap(),
                ),
                db: Some(Arc::new(Mutex::new(authority))),
            }
        } else {
            let mut senders = Vec::new();
            let mut threads = Vec::new();
            for db in std::iter::once(authority).chain(readers) {
                // Admission permits bound active + queued work across all actor lanes.
                let (tx, rx) = mpsc::channel::<Work>();
                let faulted = Arc::clone(&faulted);
                senders.push(tx);
                threads.push(thread::spawn(move || {
                    while let Ok(work) = rx.recv() {
                        work.apply(&db, true, &faulted);
                    }
                }));
            }
            Backend::Actors {
                senders,
                threads,
                next: AtomicUsize::new(0),
            }
        };
        Self {
            backend,
            capacity,
            in_flight: Arc::new(AtomicUsize::new(0)),
            idle: Arc::new(Notify::new()),
            faulted,
            closed: false,
        }
    }

    fn submit<T: Send + 'static>(
        &self,
        route: Route,
        action: impl FnOnce(&Database) -> SqlResult<T> + Send + 'static,
    ) -> Result<Ticket<T>, Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.faulted.load(Ordering::Acquire) {
            return Err(Error::Faulted);
        }
        self.in_flight
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < self.capacity).then_some(count + 1)
            })
            .map_err(|_| Error::Full)?;
        let (tx, rx) = oneshot::channel();
        let work = Work {
            ready: Instant::now(),
            route,
            action: Box::new(move |db| action(db).map(|value| Box::new(value) as _)),
            reply: tx,
            permit: Permit {
                in_flight: Arc::clone(&self.in_flight),
                idle: Arc::clone(&self.idle),
            },
        };
        match &self.backend {
            Backend::Lock { runtime, db } => {
                let db = Arc::clone(db.as_ref().unwrap());
                let faulted = Arc::clone(&self.faulted);
                runtime.as_ref().unwrap().spawn_blocking(move || {
                    // Production has the same Arc<Mutex<Database>>/Tokio-blocking boundary.
                    match db.lock() {
                        Ok(db) => work.apply(&db, false, &faulted),
                        Err(_) => work.reject(Error::Faulted),
                    }
                });
            }
            Backend::Actors { senders, next, .. } => {
                let index = if route == Route::Independent && senders.len() > 1 {
                    1 + next.fetch_add(1, Ordering::Relaxed) % (senders.len() - 1)
                } else {
                    0
                };
                senders[index].send(work).map_err(|_| Error::Closed)?;
            }
        }
        Ok(Ticket(rx, std::marker::PhantomData))
    }

    fn call<T: Send + 'static>(
        &self,
        route: Route,
        action: impl FnOnce(&Database) -> SqlResult<T> + Send + 'static,
    ) -> Result<T, Error> {
        self.submit(route, action)?.receive().0
    }

    fn close(&mut self) -> Instant {
        self.closed = true;
        match &mut self.backend {
            Backend::Lock { runtime, db } => {
                let runtime = runtime.take().unwrap();
                // Mirror explicit application drain. Runtime drop waits on already-running
                // blocking work, but may cancel queued work that has not yet started.
                runtime.block_on(async {
                    while self.in_flight.load(Ordering::Acquire) > 0 {
                        self.idle.notified().await;
                    }
                });
                drop(runtime);
                drop(db.take());
            }
            Backend::Actors {
                senders, threads, ..
            } => {
                senders.clear();
                for handle in threads.drain(..) {
                    handle.join().unwrap();
                }
            }
        }
        assert_eq!(self.in_flight.load(Ordering::Acquire), 0);
        Instant::now()
    }
}

fn ro(path: &Path) -> Database {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .unwrap();
    conn.execute_batch(
        "PRAGMA query_only=ON; PRAGMA busy_timeout=5000; PRAGMA foreign_keys=ON;
         PRAGMA cache_size=-16000; PRAGMA temp_store=MEMORY;",
    )
    .unwrap();
    conn.set_prepared_statement_cache_capacity(256);
    Database::from_connection(conn)
}

fn readers(variant: Variant, path: Option<&Path>) -> Vec<Database> {
    match (variant, path) {
        (Variant::Pool, Some(path)) => vec![ro(path), ro(path)],
        // Each :memory: connection is its own database. Keep the authoritative connection.
        _ => vec![],
    }
}

fn app(id: &str, version: String, stamp: i64) -> InstalledApp {
    InstalledApp {
        app_id: id.into(),
        app_name: id.into(),
        version,
        version_source: Default::default(),
        installed_at: stamp,
        install_method: "portable".into(),
        install_scope: None,
        install_path: format!("/evaluation-fixture/{id}"),
        asset_name: "fixture.tar.gz".into(),
        asset_sha256: "a".repeat(64),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    }
}

fn publish_scan(
    db: &Database,
    id: &str,
    revision: u64,
    row_rev: i64,
    missing: &[String],
    uncertain: &[String],
) -> SqlResult<bool> {
    // Same two fences as desktop::installer::managed::commit_inventory, using production DAO.
    db.in_write_scope(|| {
        if db.inventory_revision() != revision || db.installation_revision(id)? != row_rev {
            return Ok(false);
        }
        db.publish_inventory(missing, uncertain);
        Ok(true)
    })
}

struct Fixture {
    sources: Vec<(String, Vec<CatalogItem>)>,
    installed: Vec<InstalledApp>,
    cache_ids: Vec<String>,
}

fn put_catalog(db: &Database, url: &str, items: &[CatalogItem], etag: String) -> SqlResult<()> {
    db.with_immediate_transaction(|| {
        db.save_catalog_snapshot_in_tx(
            url,
            &StoredCatalogSnapshot {
                items: items.to_vec(),
                etag: Some(etag),
                trusted: true,
            },
        )?;
        for item in items {
            db.upsert_catalog_item_in_tx(item, url)?;
        }
        db.bump_catalog_projection_revision_in_tx()
    })
}

fn fixture(db: &Database, seed: &Path, busy: bool) -> Fixture {
    let entries: Vec<CatalogItem> = serde_json::from_slice(&std::fs::read(seed).unwrap()).unwrap();
    assert_eq!(entries.len(), 366);
    let sources = (0..if busy { 4 } else { 1 })
        .map(|i| {
            let mut items = entries.clone();
            if i != 0 {
                for item in &mut items {
                    item.owner = format!("fixture{i}-{}", item.owner);
                    item.id = format!("{}/{}", item.owner, item.repo);
                }
            }
            (format!("https://fixture.invalid/source-{i}.json"), items)
        })
        .collect::<Vec<_>>();
    let n = if busy { 240 } else { 24 };
    let installed = entries[..n]
        .iter()
        .enumerate()
        .map(|(i, item)| app(&item.id, item.default_version.clone(), i as i64))
        .collect::<Vec<_>>();
    let cache = entries[..n]
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let mut summary = item.to_summary();
            summary.core.owner = "fixture-external".into();
            summary.core.repo = format!("repo-{i}");
            summary.core.id = format!("fixture-external/repo-{i}");
            RepoCardUpsert {
                summary,
                confirmed_other: false,
                is_private: None,
            }
        })
        .collect::<Vec<_>>();
    let cache_ids = cache
        .iter()
        .map(|row| row.summary.core.id.clone())
        .collect();
    db.with_immediate_transaction(|| {
        for (key, value) in [
            ("theme", "dark"),
            ("locale", "zh-CN"),
            ("active_mirror", "direct"),
            ("detail_cache_ttl_minutes", "60"),
            (yezi_core::window_size::SAVED_SIZE_KEY, "1400x900"),
        ] {
            db.set_setting(key, value)?;
        }
        for (key, value) in PREFS
            .into_iter()
            .zip(["[\"linux\"]", "linux", "7", "{}", "{}", "{}"])
        {
            db.set_ui_pref(key, value)?;
        }
        for a in &installed {
            db.save_installed_app(a)?;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(db.upsert_repo_cards_batch(&cache).unwrap(), n);
    for (url, items) in &sources {
        put_catalog(db, url, items, "initial".into()).unwrap();
    }
    assert_eq!(db.count_catalog_apps().unwrap(), sources.len() * 366);
    Fixture {
        sources,
        installed,
        cache_ids,
    }
}

fn micros(duration: Duration) -> u64 {
    duration.as_micros().try_into().unwrap()
}

fn rss_bytes() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kib: u64 = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    kib * 1024
}

fn performance(variant: Variant, path: &Path, seed: &Path, busy: bool) {
    let db = Database::open(path).unwrap();
    let journal: String = db
        .conn()
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    let input = Arc::new(fixture(&db, seed, busy));
    let mut executor = Engine::new(variant, db, readers(variant, Some(path)), CAPACITY);
    let (startup_result, startup) = executor
        .submit(Route::Independent, |db| {
            db.in_read_scope(|| {
                Ok((
                    db.get_all_settings()?.len(),
                    db.get_ui_prefs(&PREFS)?.len(),
                    db.list_catalog_apps()?.len(),
                ))
            })
        })
        .unwrap()
        .receive();
    let (settings, prefs, catalog) = startup_result.unwrap();
    assert_eq!((prefs, catalog), (PREFS.len(), input.sources.len() * 366));
    let steady_start = Instant::now();
    let mut tickets = Vec::new();
    let mut schedule = |name, ticket| tickets.push((name, ticket, Instant::now()));
    for wave in 0..WAVES {
        let deadline = steady_start + PERIOD * wave as u32;
        thread::sleep(deadline.saturating_duration_since(Instant::now()));
        let source = if busy { wave / 8 % 4 } else { 0 };
        let long = wave % if busy { 8 } else { 16 } == 0;
        let input_a = Arc::clone(&input);
        // Lane 0: an actual full per-source transaction, or authoritative inventory publication.
        let name = if long {
            "catalog_commit"
        } else {
            "scan_commit"
        };
        schedule(
            name,
            executor.submit(Route::Write, move |db| {
                if long {
                    let (url, items) = &input_a.sources[source];
                    return put_catalog(db, url, items, format!("fixture-round-{wave}"));
                }
                let id = &input_a.installed[0].app_id;
                let rev = db.inventory_revision();
                let row_rev = db.installation_revision(id)?;
                let missing = if wave % 3 == 0 {
                    vec![id.clone()]
                } else {
                    vec![]
                };
                let uncertain = if wave % 3 == 1 {
                    vec![id.clone()]
                } else {
                    vec![]
                };
                assert!(publish_scan(db, id, rev, row_rev, &missing, &uncertain)?);
                Ok(())
            }),
        );
        let mut next_app = input.installed[1 + wave % (input.installed.len() - 1)].clone();
        next_app.version = format!("1.2.{wave}");
        // Lane 1: installed row plus local result invalidation within the real transaction API.
        schedule(
            "install_commit",
            executor.submit(Route::Write, move |db| {
                db.with_immediate_transaction(|| {
                    db.save_installed_app(&next_app)?;
                    db.remove_update_result(&next_app.app_id)?;
                    Ok(())
                })
            }),
        );
        let input_r = Arc::clone(&input);
        // Lane 2: read-only repository-card hydration / ETag. Local search itself is in memory.
        schedule(
            "cache_read",
            executor.submit(Route::Independent, move |db| {
                if wave % 8 == 7 {
                    assert!(db
                        .get_catalog_source_etag(&input_r.sources[source].0)?
                        .is_some());
                } else {
                    let ids = &input_r.cache_ids[..if busy { 60 } else { 12 }];
                    let cards = db.get_repo_card_snapshots_batch(ids)?;
                    assert_eq!(cards.len(), ids.len());
                    black_box(cards);
                }
                Ok(())
            }),
        );
        let input_i = Arc::clone(&input);
        // Lane 3: inventory projection. This must never be routed to read-only connections.
        schedule(
            "inventory_read",
            executor.submit(Route::AuthorityRead, move |db| {
                let id = &input_i.installed[0].app_id;
                let point = db.get_installed_app(id)?;
                if wave % 4 == 0 {
                    let all = db.get_installed_apps()?;
                    assert_eq!(all.iter().any(|row| row.app_id == *id), point.is_some());
                    black_box(all);
                }
                Ok(())
            }),
        );
    }
    let close_requested = Instant::now();
    let closed = executor.close();
    let mut last = steady_start;
    let mut version_waves = Vec::new();
    let mut committed_catalogs = 0;
    let timings = tickets
        .into_iter()
        .enumerate()
        .map(|(i, (kind, ticket, submitted))| {
            let ticket: Result<Ticket<()>, Error> = ticket;
            let ticket = match ticket {
                Ok(ticket) => ticket,
                Err(Error::Full) => {
                    return json!([
                        kind,
                        null,
                        null,
                        micros(submitted.duration_since(steady_start))
                    ]);
                }
                Err(error) => panic!("admission failed unexpectedly: {error:?}"),
            };
            let (result, t) = ticket.receive();
            result.unwrap();
            last = last.max(t.done);
            match kind {
                "install_commit" => version_waves.push(i / 4),
                "catalog_commit" => committed_catalogs += 1,
                _ => {}
            }
            json!([
                kind,
                micros(t.start.duration_since(t.ready)),
                micros(t.done.duration_since(t.start)),
                micros(t.ready.duration_since(steady_start))
            ])
        })
        .collect::<Vec<_>>();
    // Both accepted writes and manifest projection revision must survive process-style reopen.
    let reopened = Database::open(path).unwrap();
    assert_eq!(
        reopened.get_managed_records().unwrap().len(),
        input.installed.len()
    );
    assert_eq!(
        reopened.catalog_projection_revision().unwrap() as usize,
        input.sources.len() + committed_catalogs
    );
    let mut expected_versions = std::collections::HashMap::new();
    for wave in version_waves {
        let id = &input.installed[1 + wave % (input.installed.len() - 1)].app_id;
        expected_versions.insert(id, wave);
    }
    // Baseline mutex scheduling does not order simultaneous completion, but the paced arrival
    // orders sequential requests for a specific app (at least 23 waves apart).
    for (id, wave) in expected_versions {
        assert_eq!(
            reopened.get_managed_record(id).unwrap().unwrap().version,
            format!("1.2.{wave}")
        );
    }
    eprintln!(
        "WAL complete: {variant:?} {}, committed rows/revisions checked",
        if busy { "busy" } else { "small" }
    );
    println!(
        "{}",
        json!({
            "variant": format!("{variant:?}").to_lowercase(), "size": if busy { "busy" } else { "small" },
            "sqlite": rusqlite::version(), "journal": journal,
            "steady_us": micros(last.max(close_requested).duration_since(steady_start)),
            "close_total_us": micros(closed.duration_since(close_requested)),
            "exit_after_drain_us": micros(closed.duration_since(last.max(close_requested))),
            "rss_bytes": rss_bytes(),
            "startup": [settings, prefs, catalog, micros(startup.done.duration_since(startup.ready))],
            "samples": timings
        })
    );
}

fn check_inventory(engine: &Engine, version: Option<&'static str>) {
    // Alternate issuing threads; point and list legitimately use one authority while hidden
    // still has its persisted managed row.
    for read_list in [false, true] {
        let found = thread::scope(|s| {
            s.spawn(move || {
                engine.call(Route::AuthorityRead, move |db| {
                    if read_list {
                        Ok(db
                            .get_installed_apps()?
                            .into_iter()
                            .find(|r| r.app_id == "fixture/widget"))
                    } else {
                        db.get_installed_app("fixture/widget")
                    }
                })
            })
            .join()
            .unwrap()
        })
        .unwrap();
        assert_eq!(found.as_ref().map(|r| r.version.as_str()), version);
    }
    assert!(engine
        .call(Route::AuthorityRead, |db| db
            .get_managed_record("fixture/widget"))
        .unwrap()
        .is_some());
}

fn correctness(variant: Variant, path: Option<&Path>) {
    let db = path
        .map_or_else(Database::open_in_memory, Database::open)
        .unwrap();
    let journal: String = db
        .conn()
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(journal, if path.is_some() { "wal" } else { "memory" });
    db.save_installed_app(&app("fixture/widget", "1.0".into(), 0))
        .unwrap();
    db.set_setting("theme", "dark").unwrap();
    let mut engine = Engine::new(variant, db, readers(variant, path), 2);
    check_inventory(&engine, Some("1.0"));
    let hidden = |db: &Database| {
        let id = "fixture/widget";
        let rev = db.inventory_revision();
        let row_rev = db.installation_revision(id)?;
        publish_scan(db, id, rev, row_rev, &[id.into()], &[])
    };
    assert!(engine.call(Route::Write, hidden).unwrap());
    check_inventory(&engine, None);
    if variant == Variant::Pool {
        if let Some(path) = path {
            // Negative control: asking a fresh RO connection for installation visibility lies.
            let raw = ro(path);
            assert!(raw.get_installed_app("fixture/widget").unwrap().is_some());
            assert!(raw.set_setting("theme", "light").is_err());
            for _ in 0..2 {
                assert!(engine
                    .call(Route::Independent, |db| {
                        db.conn()
                            .pragma_query_value(None, "query_only", |r| r.get::<_, bool>(0))
                    })
                    .unwrap());
            }
        } else {
            assert!(
                matches!(&engine.backend, Backend::Actors { senders, .. } if senders.len() == 1)
            );
        }
    }

    let revision = engine
        .call(Route::AuthorityRead, |db| {
            Ok((
                db.inventory_revision(),
                db.installation_revision("fixture/widget")?,
            ))
        })
        .unwrap();
    assert!(engine
        .call(Route::Write, move |db| {
            publish_scan(
                db,
                "fixture/widget",
                revision.0,
                revision.1,
                &[],
                &["fixture/widget".into()],
            )
        })
        .unwrap());
    check_inventory(&engine, None); // uncertain retains hidden

    assert_eq!(
        engine.call(Route::Write, |db| db.with_immediate_transaction(|| {
            db.save_installed_app(&app("fixture/widget", "abort".into(), 1))?;
            db.publish_inventory(&["other/widget".into()], &[]);
            Err::<(), _>(rusqlite::Error::InvalidQuery)
        })),
        Err(Error::Sql)
    );
    let after_rollback = engine
        .call(Route::AuthorityRead, |db| {
            Ok((
                db.inventory_revision(),
                db.installation_revision("fixture/widget")?,
                db.get_managed_record("fixture/widget")?.unwrap().version,
            ))
        })
        .unwrap();
    assert_eq!(after_rollback, (revision.0, revision.1, "1.0".into()));
    check_inventory(&engine, None);

    let committed_revision = engine
        .call(Route::Write, move |db| {
            assert!(publish_scan(
                db,
                "fixture/widget",
                revision.0,
                revision.1,
                &[],
                &[]
            )?);
            Ok((
                db.inventory_revision(),
                db.installation_revision("fixture/widget")?,
            ))
        })
        .unwrap();
    check_inventory(&engine, Some("1.0")); // restored after evidence returns
    engine
        .call(Route::Write, |db| {
            db.with_immediate_transaction(|| {
                db.save_installed_app(&app("fixture/widget", "2.0".into(), 2))
            })
        })
        .unwrap();
    assert!(!engine
        .call(Route::Write, move |db| {
            publish_scan(
                db,
                "fixture/widget",
                committed_revision.0,
                committed_revision.1,
                &["fixture/widget".into()],
                &[],
            )
        })
        .unwrap());
    check_inventory(&engine, Some("2.0")); // stale scan cannot hide reinstall
    assert!(engine
        .call(Route::Write, |db| {
            let id = "fixture/widget";
            publish_scan(
                db,
                id,
                db.inventory_revision(),
                db.installation_revision(id)?,
                &[],
                &[id.into()],
            )
        })
        .unwrap());
    check_inventory(&engine, Some("2.0")); // uncertain does not hide a previously visible row

    // Contain a panic before it escapes the transaction closure: the real rollback restores
    // both SQLite and the connection-local projection. Do not "fix" production in a benchmark.
    assert_eq!(
        engine.call(Route::Write, |db| db.with_immediate_transaction(|| {
            catch_unwind(AssertUnwindSafe(|| {
                db.save_installed_app(&app("fixture/widget", "panic-in-tx".into(), 3))
                    .unwrap();
                db.publish_inventory(&["fixture/widget".into()], &[]);
                panic!("intentional contained DAO panic");
            }))
            .map_err(|_| rusqlite::Error::InvalidQuery)
        })),
        Err(Error::Sql)
    );
    assert_eq!(
        engine.call(Route::Write, |_| -> SqlResult<()> {
            panic!("intentional job panic outside transaction");
        }),
        Err(Error::Panicked)
    );
    check_inventory(&engine, Some("2.0"));

    if variant == Variant::Pool && path.is_some() {
        // Concurrent reader sees the old *committed* ETag/settings during a writer transaction;
        // after commit the next read observes the new setting. No mixed-row snapshot was sold.
        let (entered_s, entered_r) = mpsc::channel();
        let (commit_s, commit_r) = mpsc::channel();
        let writer = engine
            .submit(Route::Write, move |db| {
                db.with_immediate_transaction(|| {
                    db.set_setting("theme", "light")?;
                    entered_s.send(()).unwrap();
                    commit_r.recv_timeout(Duration::from_secs(3)).unwrap();
                    Ok(())
                })
            })
            .unwrap();
        entered_r.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(
            engine
                .call(Route::Independent, |db| db.get_setting("theme"))
                .unwrap()
                .as_deref(),
            Some("dark")
        );
        commit_s.send(()).unwrap();
        writer.receive().0.unwrap();
        assert_eq!(
            engine
                .call(Route::Independent, |db| db.get_setting("theme"))
                .unwrap()
                .as_deref(),
            Some("light")
        );
    }

    let (entered_s, entered_r) = mpsc::channel();
    let (release_s, release_r) = mpsc::channel();
    let in_progress = engine
        .submit(Route::Write, move |db| {
            entered_s.send(()).unwrap();
            release_r.recv_timeout(Duration::from_secs(3)).unwrap();
            db.set_setting("in-progress", "durable")
        })
        .unwrap();
    entered_r.recv_timeout(Duration::from_secs(3)).unwrap();
    let ran = Arc::new(AtomicBool::new(false));
    let mark = Arc::clone(&ran);
    let canceled = engine
        .submit(Route::AuthorityRead, move |db| {
            mark.store(true, Ordering::Release);
            db.get_installed_app("fixture/widget")
        })
        .unwrap();
    assert!(matches!(
        engine.submit(Route::Write, |_| Ok(())),
        Err(Error::Full)
    ));
    drop(canceled);
    release_s.send(()).unwrap();
    in_progress.receive().0.unwrap();

    // A subsequent acknowledged authority job guarantees preceding serialized messages ran
    // or were discarded; lock baseline shutdown joins all detached blocking jobs.
    let persisted = Arc::new(AtomicBool::new(false));
    let saved = Arc::clone(&persisted);
    let detached_write = engine
        .submit(Route::Write, move |db| {
            db.set_setting("detached", "durable")?;
            assert_eq!(db.get_setting("detached")?.as_deref(), Some("durable"));
            saved.store(true, Ordering::Release);
            Ok(())
        })
        .unwrap();
    drop(detached_write);
    let close_start = Instant::now();
    let closed = engine.close();
    assert!(closed.duration_since(close_start) <= Duration::from_millis(250));
    assert!(matches!(
        engine.submit(Route::Write, |_| Ok(())),
        Err(Error::Closed)
    ));
    assert!(persisted.load(Ordering::Acquire));
    assert_eq!(ran.load(Ordering::Acquire), variant == Variant::Lock);
    if let Some(path) = path {
        let reopened = Database::open(path).unwrap();
        for key in ["in-progress", "detached"] {
            assert_eq!(
                reopened.get_setting(key).unwrap().as_deref(),
                Some("durable")
            );
        }
        assert_eq!(
            reopened
                .get_installed_app("fixture/widget")
                .unwrap()
                .unwrap()
                .version,
            "2.0"
        );
    }
    // A leaked panic through the production transaction closure is a separate negative control.
    // Test against a private disposable connection, not the evaluated fixture.
    let disposable = Database::open_in_memory().unwrap();
    let escaped = catch_unwind(AssertUnwindSafe(|| {
        disposable.with_immediate_transaction(|| -> SqlResult<()> {
            disposable.save_installed_app(&app("discard/me", "never commit".into(), 1))?;
            panic!("intentional escaped transaction panic control");
        })
    }));
    assert!(escaped.is_err() && !disposable.conn().is_autocommit());
    drop(disposable);

    let disposable_path = path.map(|p| p.with_extension("escaped.sqlite3"));
    let disposable = disposable_path
        .as_deref()
        .map_or_else(Database::open_in_memory, Database::open)
        .unwrap();
    let mut guarded = Engine::new(variant, disposable, vec![], 2);
    assert_eq!(
        guarded.call(Route::Write, |db| db.with_immediate_transaction(
            || -> SqlResult<()> {
                db.save_installed_app(&app("discard/me", "never commit".into(), 1))?;
                panic!("intentional uncontained actor panic control");
            }
        )),
        Err(Error::Panicked)
    );
    assert!(matches!(
        guarded.submit(Route::AuthorityRead, |db| db.get_installed_apps()),
        Err(Error::Faulted)
    ));
    guarded.close();
    if let Some(path) = disposable_path {
        assert!(Database::open(path)
            .unwrap()
            .get_managed_record("discard/me")
            .unwrap()
            .is_none());
    }
    println!(
        "{}",
        json!({
            "variant": format!("{variant:?}").to_lowercase(), "journal": journal,
            "inventory": "cross-thread list/point, hidden/restored/reinstalled/uncertain/stale fenced/transaction rollback",
            "pool_readonly": variant == Variant::Pool && path.is_some(),
            "memory_pool_fallback": variant == Variant::Pool && path.is_none(),
            "read_cancel_skips_queued_work": variant != Variant::Lock,
            "queue_full_rejected": true, "detached_write_drained": true, "write_reopened": path.is_some(),
            "panic_outside_transaction_isolated": true,
            "contained_panic_rolled_back": true,
            "escaped_dao_panic_leaves_transaction": true,
            "escaped_panic_executor_fails_closed": true,
            "closed_rejects_new_work": true, "close_total_us": micros(closed.duration_since(close_start))
        })
    );
}

fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    match args.get(1).map(String::as_str) {
        Some("perf") => performance(Variant::parse(&args[2]), Path::new(&args[4]), Path::new(&args[5]), match args[3].as_str() {
            "small" => false, "busy" => true, _ => panic!("unknown workload"),
        }),
        Some("correct") => correctness(Variant::parse(&args[2]), args.get(3).map(Path::new)),
        _ => panic!("usage: db-contention perf lock|serial|pool small|busy DB SEED | correct lock|serial|pool [DB]"),
    }
}
