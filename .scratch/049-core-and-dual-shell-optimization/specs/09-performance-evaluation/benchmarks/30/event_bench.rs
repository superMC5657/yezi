use super::*;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Barrier, RwLock,
};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::{self, error::TryRecvError};
use yezi_model::icon_meta::IconFetchCtx;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Mode {
    Current,
    SharedGate,
    SharedPayload,
    Atomic,
}
impl Mode {
    fn parse(name: &str) -> Self {
        match name {
            "base" => Self::Current,
            "fast" => Self::SharedGate,
            "shared" => Self::SharedPayload,
            "atomic" => Self::Atomic,
            _ => panic!("unknown mode"),
        }
    }
}
#[derive(Clone)]
enum CandidateEvent {
    Owned(CoreEvent),
    SharedUpdate(Arc<UpdateItem>),
}
impl CandidateEvent {
    fn borrowed(&self) -> Option<&CoreEvent> {
        match self {
            Self::Owned(e) => Some(e),
            _ => None,
        }
    }
    fn owned(self) -> CoreEvent {
        match self {
            Self::Owned(e) => e,
            Self::SharedUpdate(e) => CoreEvent::UpdateItemFound(Arc::unwrap_or_clone(e)),
        }
    }
}
#[derive(Default)]
struct AtomicMarks {
    oauth: AtomicU64,
    affinity: AtomicU64,
    catalog: AtomicU64,
    finished: AtomicU64,
    finish: Mutex<Option<UpdateCheckFinished>>,
}
impl AtomicMarks {
    fn update(&self, event: &CoreEvent) {
        match event {
            CoreEvent::OAuthExpired => {
                self.oauth.fetch_add(1, Ordering::Relaxed);
            }
            CoreEvent::AffinityUpdated => {
                self.affinity.fetch_add(1, Ordering::Relaxed);
            }
            CoreEvent::CatalogSynced => {
                self.catalog.fetch_add(1, Ordering::Relaxed);
            }
            CoreEvent::UpdateCheckFinished(p) => {
                self.finished.fetch_add(1, Ordering::Relaxed);
                *self.finish.lock().unwrap() = Some(p.clone());
            }
            _ => {}
        }
    }
    fn read(&self) -> SignalMarks {
        SignalMarks {
            oauth_expired: self.oauth.load(Ordering::Relaxed),
            affinity_updated: self.affinity.load(Ordering::Relaxed),
            catalog_synced: self.catalog.load(Ordering::Relaxed),
            update_check_finished: self.finished.load(Ordering::Relaxed),
            last_update_check: self.finish.lock().unwrap().clone(),
        }
    }
}
enum Gate {
    Shared(RwLock<SignalMarks>),
    Locked(Mutex<SignalMarks>),
    Atomic(Mutex<()>, AtomicMarks),
}
impl Gate {
    fn signal(event: &CoreEvent) -> bool {
        matches!(
            event,
            CoreEvent::OAuthExpired
                | CoreEvent::AffinityUpdated
                | CoreEvent::CatalogSynced
                | CoreEvent::UpdateCheckFinished(_)
        )
    }
    fn emit(&self, event: CoreEvent, send: impl FnOnce(CoreEvent)) {
        let timing = mark_start();
        match self {
            Self::Shared(lock) if Self::signal(&event) => {
                let mut marks = lock.write().unwrap();
                mark_wait(timing);
                marks.observe(&event);
                send(event);
            }
            Self::Shared(lock) => {
                let _publication = lock.read().unwrap();
                mark_wait(timing);
                send(event);
            }
            Self::Locked(lock) => {
                let mut marks = lock.lock().unwrap();
                mark_wait(timing);
                marks.observe(&event);
                send(event);
            }
            Self::Atomic(lock, marks) => {
                let _publication = lock.lock().unwrap();
                mark_wait(timing);
                marks.update(&event);
                send(event);
            }
        }
    }
    fn cut<R>(&self, f: impl FnOnce(SignalMarks) -> R) -> R {
        match self {
            Self::Shared(lock) => {
                let marks = lock.write().unwrap();
                f(marks.clone())
            }
            Self::Locked(lock) => {
                let marks = lock.lock().unwrap();
                f(marks.clone())
            }
            Self::Atomic(lock, marks) => {
                let _publication = lock.lock().unwrap();
                f(marks.read())
            }
        }
    }
}
enum Hub {
    Actual(EventHub),
    Prototype {
        tx: broadcast::Sender<CandidateEvent>,
        gate: Gate,
        use_shared: bool,
    },
}
enum Receiver {
    Actual(broadcast::Receiver<CoreEvent>),
    Prototype(broadcast::Receiver<CandidateEvent>),
}
impl Hub {
    fn new(mode: Mode, cap: usize) -> Self {
        if mode == Mode::Current {
            return Self::Actual(EventHub::new(cap));
        }
        let (tx, _) = broadcast::channel(cap);
        let gate = match mode {
            Mode::SharedGate => Gate::Shared(RwLock::default()),
            Mode::SharedPayload => Gate::Locked(Mutex::default()),
            Mode::Atomic => Gate::Atomic(Mutex::default(), AtomicMarks::default()),
            _ => unreachable!(),
        };
        Self::Prototype {
            tx,
            gate,
            use_shared: mode == Mode::SharedPayload,
        }
    }
    fn emit(&self, event: CoreEvent) {
        match self {
            Self::Actual(hub) => hub.emit(event),
            Self::Prototype {
                tx,
                gate,
                use_shared,
            } => gate.emit(event, |event| {
                let event = match event {
                    CoreEvent::UpdateItemFound(v) if *use_shared => {
                        CandidateEvent::SharedUpdate(Arc::new(v))
                    }
                    e => CandidateEvent::Owned(e),
                };
                let _ = tx.send(event);
            }),
        }
    }
    fn subscribe(&self) -> (Receiver, SignalMarks) {
        match self {
            Self::Actual(hub) => {
                let (rx, m) = hub.subscribe_with_marks();
                (Receiver::Actual(rx), m)
            }
            Self::Prototype { tx, gate, .. } => {
                gate.cut(|m| (Receiver::Prototype(tx.subscribe()), m))
            }
        }
    }
    fn cut(&self, receiver: &mut Receiver) -> (SignalMarks, Vec<CoreEvent>) {
        match (self, receiver) {
            (Self::Actual(h), Receiver::Actual(r)) => h.fence().cut(r),
            (Self::Prototype { gate, .. }, Receiver::Prototype(r)) => gate.cut(|m| {
                let fresh = r.resubscribe();
                let mut pending = Vec::new();
                loop {
                    match r.try_recv() {
                        Ok(e) => pending.push(e.owned()),
                        Err(TryRecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
                *r = fresh;
                (m, pending)
            }),
            _ => unreachable!(),
        }
    }
}
impl Receiver {
    fn next(&mut self) -> CandidateEvent {
        match self {
            Self::Actual(r) => CandidateEvent::Owned(r.blocking_recv().unwrap()),
            Self::Prototype(r) => r.blocking_recv().unwrap(),
        }
    }
    fn poll(&mut self) -> Result<CoreEvent, TryRecvError> {
        match self {
            Self::Actual(r) => r.try_recv(),
            Self::Prototype(r) => r.try_recv().map(CandidateEvent::owned),
        }
    }
}

fn payload(row: &Value) -> CoreEvent {
    let v = &row["payload"];
    match row["type"].as_str().unwrap() {
        "DownloadProgress" => {
            CoreEvent::DownloadProgress(serde_json::from_value(v.clone()).unwrap())
        }
        "UpdateItemFound" => CoreEvent::UpdateItemFound(serde_json::from_value(v.clone()).unwrap()),
        "QuotaUpdated" => CoreEvent::QuotaUpdated(serde_json::from_value(v.clone()).unwrap()),
        "WatchUpdated" => CoreEvent::WatchUpdated(serde_json::from_value(v.clone()).unwrap()),
        "CatalogSynced" => CoreEvent::CatalogSynced,
        "AffinityUpdated" => CoreEvent::AffinityUpdated,
        "OAuthExpired" => CoreEvent::OAuthExpired,
        "IconReady" => CoreEvent::IconReady(IconReadyPayload {
            id: v["id"].as_str().unwrap().into(),
            path: v["path"].as_str().unwrap().into(),
            url: v["url"].as_str().unwrap().into(),
            level: v["level"].as_i64().unwrap() as i32,
            via: v["via"].as_str().unwrap().into(),
            context: IconFetchCtx::Search {
                search_id: v["context"]["search_id"].as_str().unwrap().into(),
                gen: v["context"]["gen"].as_u64().unwrap(),
            },
        }),
        "UpdateCheckProgress" => CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
            checked: v["checked"].as_u64().unwrap() as usize,
            total: v["total"].as_u64().unwrap() as usize,
            app_id: v["app_id"].as_str().unwrap().into(),
            app_name: v["app_name"].as_str().unwrap().into(),
        }),
        "UpdateCheckFinished" => CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: v["total_checked"].as_u64().unwrap() as usize,
            total_found: v["total_found"].as_u64().unwrap() as usize,
        }),
        unknown => panic!("unknown input {unknown}"),
    }
}
fn encode(e: &CoreEvent) -> Value {
    match e {
        CoreEvent::DownloadProgress(p) => serde_json::to_value(p).unwrap(),
        CoreEvent::IconReady(p) => serde_json::to_value(p).unwrap(),
        CoreEvent::UpdateCheckProgress(p) => serde_json::to_value(p).unwrap(),
        CoreEvent::UpdateItemFound(p) => serde_json::to_value(p).unwrap(),
        CoreEvent::UpdateCheckFinished(p) => serde_json::to_value(p).unwrap(),
        CoreEvent::QuotaUpdated(p) => serde_json::to_value(p).unwrap(),
        CoreEvent::WatchUpdated(p) => serde_json::to_value(p).unwrap(),
        _ => json!({}),
    }
}
fn crc_item(p: &UpdateItem) -> usize {
    p.app_id.len() + p.changelog.len()
}
fn crc(e: &CoreEvent) -> usize {
    match e {
        CoreEvent::DownloadProgress(p) => p.task_id.len() + p.downloaded_bytes as usize,
        CoreEvent::IconReady(p) => p.id.len() + p.url.len(),
        CoreEvent::UpdateItemFound(p) => crc_item(p),
        CoreEvent::UpdateCheckProgress(p) => p.app_id.len() + p.checked,
        CoreEvent::UpdateCheckFinished(p) => p.total_checked + p.total_found,
        CoreEvent::OAuthExpired => 31,
        CoreEvent::CatalogSynced => 29,
        CoreEvent::AffinityUpdated => 37,
        CoreEvent::WatchUpdated(p) => p.app_id.len(),
        CoreEvent::QuotaUpdated(p) => p.host.len(),
    }
}
fn consume(e: CandidateEvent, consumer: usize, transport_only: bool) -> usize {
    if transport_only {
        return match e {
            CandidateEvent::Owned(value) => crc(&value),
            CandidateEvent::SharedUpdate(value) => crc_item(&value),
        };
    }
    // Only one façade consumes a UI-style owned value; additional subscribers are diagnostic.
    // This retains the known update clone/Tauri serde costs without running a mock WebView.
    if consumer == 0 {
        match e {
            CandidateEvent::Owned(CoreEvent::UpdateItemFound(value)) => {
                let owned = std::hint::black_box(value.clone());
                std::hint::black_box(serde_json::to_vec(&owned).unwrap());
                crc_item(&owned)
            }
            CandidateEvent::SharedUpdate(value) => {
                let owned = std::hint::black_box((*value).clone());
                std::hint::black_box(serde_json::to_vec(&owned).unwrap());
                crc_item(&owned)
            }
            value => crc(value.borrowed().unwrap()),
        }
    } else {
        match e {
            CandidateEvent::Owned(value) => crc(&value),
            CandidateEvent::SharedUpdate(value) => crc_item(&value),
        }
    }
}

fn correctness(input: &[(String, u64, CoreEvent)], mode: Mode, subs: usize) {
    let hub = Hub::new(mode, 512);
    let mut receivers: Vec<_> = (0..subs).map(|_| hub.subscribe()).collect();
    let mut expected = SignalMarks::default();
    for (_, _, e) in input {
        expected.observe(e);
        hub.emit(e.clone());
    }
    for (r, m) in &mut receivers {
        for (_, _, e) in input {
            let observed = r.poll().unwrap();
            assert_eq!(crc(&observed), crc(e));
            assert_eq!(encode(&observed), encode(e));
            m.observe(&observed);
        }
        assert_eq!(*m, expected);
        assert!(matches!(r.poll(), Err(TryRecvError::Empty)));
    }

    let mut fast = hub.subscribe().0;
    let (mut slow, mut seen) = hub.subscribe();
    for round in 1..=3 {
        for (i, (_, _, e)) in input.iter().cycle().take(2 * 512 + 17).enumerate() {
            hub.emit(e.clone());
            assert_eq!(crc(&fast.poll().unwrap()), crc(e));
            if i % 79 == 0 {
                hub.emit(CoreEvent::CatalogSynced);
                assert!(matches!(fast.poll(), Ok(CoreEvent::CatalogSynced)));
            }
        }
        hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: round,
            total_found: 0,
        }));
        assert!(matches!(fast.poll(), Ok(CoreEvent::UpdateCheckFinished(_))));
        assert!(matches!(slow.poll(), Err(TryRecvError::Lagged(_))));
        let (marks, retained) = hub.cut(&mut slow);
        assert!(retained.len() <= 512);
        let missed = marks.missed_since(&seen);
        assert!(
            matches!(missed.last(),Some(CoreEvent::UpdateCheckFinished(p)) if p.total_checked==round)
        );
        assert!(missed.iter().any(|x| matches!(x, CoreEvent::CatalogSynced)));
        seen = marks;
        hub.emit(CoreEvent::OAuthExpired);
        let post = slow.poll().unwrap();
        assert!(matches!(post, CoreEvent::OAuthExpired));
        seen.observe(&post);
        assert!(matches!(slow.poll(), Err(TryRecvError::Empty)));
        assert!(matches!(fast.poll(), Ok(CoreEvent::OAuthExpired)));
    }
    let check = Hub::new(mode, 512);
    let raced = Barrier::new(2);
    std::thread::scope(|scope| {
        let producer = scope.spawn(|| {
            raced.wait();
            for i in 1..=300 {
                check.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
                    total_checked: i,
                    total_found: 0,
                }));
            }
        });
        raced.wait();
        for _ in 0..400 {
            let (mut r, marks) = check.subscribe();
            let mut next = marks.update_check_finished as usize + 1;
            while let Ok(CoreEvent::UpdateCheckFinished(p)) = r.poll() {
                assert_eq!(next, p.total_checked);
                next += 1;
            }
        }
        producer.join().unwrap();
    });
    assert_eq!(check.subscribe().1.update_check_finished, 300);
    if mode == Mode::SharedGate {
        // Repeat emit/cut races with unique non-marked events; a result may be in either
        // adjacent generation but cannot appear in both. Capacity precludes genuine lag.
        let live = Hub::new(mode, 512);
        for _ in 0..32 {
            let (mut receiver, _) = live.subscribe();
            let barrier = Barrier::new(2);
            std::thread::scope(|scope| {
                let send = scope.spawn(|| {
                    barrier.wait();
                    live.emit(CoreEvent::QuotaUpdated(
                        yezi_model::models::HostQuotaEvent {
                            host: "cut-witness.invalid".into(),
                            rate_limit_remaining: Some(1),
                            rate_limit_limit: Some(2),
                            rate_limit_reset: None,
                        },
                    ));
                });
                barrier.wait();
                let (_, old) = live.cut(&mut receiver);
                send.join().unwrap();
                let from_new = usize::from(receiver.poll().is_ok());
                assert_eq!(old.len() + from_new, 1);
            });
        }
        // Exact negative control for omitting the non-signal publication gate.
        let (unchecked, mut originally) = broadcast::channel(8);
        let mut fresh = originally.resubscribe();
        unchecked.send(73_u64).unwrap();
        assert_eq!(originally.try_recv().unwrap(), fresh.try_recv().unwrap());
    }
}

#[repr(C)]
struct TimeSpec {
    sec: i64,
    nsec: i64,
}
unsafe extern "C" {
    fn clock_gettime(clock: i32, now: *mut TimeSpec) -> i32;
}
fn cpu_ns() -> u64 {
    let mut now = TimeSpec { sec: 0, nsec: 0 };
    // Linux CLOCK_PROCESS_CPUTIME_ID, counts all workers rather than scheduler wall-time.
    assert_eq!(unsafe { clock_gettime(2, &mut now) }, 0);
    (now.sec as u64) * 1_000_000_000 + now.nsec as u64
}
fn rss() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<u64>()
        .unwrap()
        * 1024
}
fn duration_ns(d: Duration) -> u64 {
    d.as_nanos().try_into().unwrap()
}

const OBSERVATIONS: usize = 128;
fn exercise(
    data: &[(String, u64, CoreEvent)],
    mode: Mode,
    subs: usize,
    producers: usize,
    transport_only: bool,
) -> Vec<[u64; 4]> {
    let hub = Hub::new(mode, 512);
    let lanes = data
        .iter()
        .map(|(lane, _, _)| lane.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let work = (0..producers)
        .map(|i| {
            data.iter()
                .filter(|(lane, _, _)| {
                    lanes.binary_search(&lane.as_str()).unwrap() % producers == i
                })
                .map(|(_, _, e)| e)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let checks = data.iter().map(|(_, _, e)| crc(e)).sum::<usize>();
    let started = Barrier::new(subs + producers + 1);
    let ended = Barrier::new(subs + producers + 1);
    let send_times = Mutex::new(Vec::new());
    let receive_times = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for lane in &work {
            let (hub, started, ended, send_times) = (&hub, &started, &ended, &send_times);
            scope.spawn(move || {
                let mut local = Vec::new();
                for _ in 0..OBSERVATIONS {
                    started.wait();
                    let t = Instant::now();
                    for event in lane {
                        hub.emit((*event).clone());
                    }
                    local.push(duration_ns(t.elapsed()));
                    ended.wait();
                }
                send_times.lock().unwrap().push(local);
            });
        }
        for id in 0..subs {
            let (mut rx, _) = hub.subscribe();
            let (started, ended, receive_times) = (&started, &ended, &receive_times);
            let n = data.len();
            scope.spawn(move || {
                let mut local = Vec::new();
                for _ in 0..OBSERVATIONS {
                    started.wait();
                    let t = Instant::now();
                    let sum = (0..n)
                        .map(|_| consume(rx.next(), id, transport_only))
                        .sum::<usize>();
                    local.push(duration_ns(t.elapsed()));
                    assert_eq!(sum, checks);
                    ended.wait();
                }
                receive_times.lock().unwrap().push(local);
            });
        }
        let mut out = Vec::new();
        for _ in 0..OBSERVATIONS {
            let cpu = cpu_ns();
            let t = Instant::now();
            started.wait();
            ended.wait();
            out.push([duration_ns(t.elapsed()), cpu_ns() - cpu, 0, 0]);
        }
        while send_times.lock().unwrap().len() != producers
            || receive_times.lock().unwrap().len() != subs
        {
            std::thread::yield_now();
        }
        for (i, row) in out.iter_mut().enumerate() {
            row[2] = send_times
                .lock()
                .unwrap()
                .iter()
                .map(|sender| sender[i])
                .max()
                .unwrap();
            row[3] = receive_times
                .lock()
                .unwrap()
                .iter()
                .map(|receiver| receiver[i])
                .max()
                .unwrap();
        }
        out
    })
}

#[test]
fn s09_event_measure() {
    let Ok(fixture) = std::env::var("YEZI_S09_EVENT_FIXTURE") else {
        return;
    };
    let raw: Value = serde_json::from_slice(&std::fs::read(fixture).unwrap()).unwrap();
    let data = raw["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["lane"].as_str().unwrap().to_string(),
                v["at_ms"].as_u64().unwrap(),
                payload(v),
            )
        })
        .collect::<Vec<_>>();
    let name = std::env::var("YEZI_S09_EVENT_MODE").unwrap();
    let mode = Mode::parse(&name);
    let subs = std::env::var("YEZI_S09_EVENT_SUBS")
        .unwrap()
        .parse()
        .unwrap();
    let n = data.len();
    if std::env::var_os("YEZI_S09_CORRECT").is_some() {
        correctness(&data, mode, subs);
        println!(
            "S09={}",
            json!({"event":raw["scenario"],"mode":name,"subs":subs,"correct":true})
        );
        return;
    }
    if std::env::var_os("YEZI_S09_PACED").is_some() {
        let (paced, lag) = paced_and_lag(&data, mode, subs);
        let diagnostic = alloc_probe(&data, mode, subs);
        println!(
            "S09={}",
            json!({"event":raw["scenario"],"mode":name,"subs":subs,
            "pace_dispatch_ns":paced,"lag_cut_ns":lag,"alloc":diagnostic})
        );
        return;
    }
    let producers = if n == 43 { 2 } else { 4 };
    let ring = exercise(&data, mode, subs, producers, true);
    let owned = exercise(&data, mode, subs, producers, false);
    println!(
        "S09={}",
        json!({"event":raw["scenario"],"mode":name,"n":n,"subs":subs,"producers":producers,
        "ring":ring,"owned":owned,"rss_bytes":rss()})
    );
}

// Diagnostic counters are disabled during performance samples. Report counts and wait
// separately rather than timing patched allocator increments in adoption experiments.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::AtomicBool;
static DIAGNOSTIC: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LOCK_NS: AtomicU64 = AtomicU64::new(0);
struct DiagnosticAllocator;
#[global_allocator]
static AUDIT: DiagnosticAllocator = DiagnosticAllocator;
unsafe impl GlobalAlloc for DiagnosticAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if DIAGNOSTIC.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, n: usize) -> *mut u8 {
        if DIAGNOSTIC.load(Ordering::Relaxed) {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            BYTES.fetch_add(n as u64, Ordering::Relaxed);
        }
        unsafe { System.realloc(p, layout, n) }
    }
}
pub(super) fn mark_start() -> Option<Instant> {
    DIAGNOSTIC.load(Ordering::Relaxed).then(Instant::now)
}
pub(super) fn mark_wait(t: Option<Instant>) {
    if let Some(t) = t {
        LOCK_NS.fetch_add(duration_ns(t.elapsed()), Ordering::Relaxed);
    }
}
fn alloc_probe(data: &[(String, u64, CoreEvent)], mode: Mode, subs: usize) -> [u64; 3] {
    let hub = Hub::new(mode, 512);
    let mut receivers = (0..subs).map(|_| hub.subscribe().0).collect::<Vec<_>>();
    ALLOCS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    LOCK_NS.store(0, Ordering::Relaxed);
    DIAGNOSTIC.store(true, Ordering::Relaxed);
    for (_, _, e) in data {
        hub.emit(e.clone());
    }
    for r in &mut receivers {
        for _ in data {
            std::hint::black_box(consume(r.next(), 0, true));
        }
    }
    DIAGNOSTIC.store(false, Ordering::Relaxed);
    [
        ALLOCS.load(Ordering::Relaxed),
        BYTES.load(Ordering::Relaxed),
        LOCK_NS.load(Ordering::Relaxed),
    ]
}
fn paced_and_lag(
    data: &[(String, u64, CoreEvent)],
    mode: Mode,
    subs: usize,
) -> (Vec<u64>, Vec<u64>) {
    let hub = Hub::new(mode, 512);
    let starts = Mutex::new(Vec::with_capacity(data.len()));
    let span = std::thread::scope(|scope| {
        let mut consumers = Vec::new();
        for _ in 0..subs {
            let (mut r, _) = hub.subscribe();
            let stamps = &starts;
            consumers.push(scope.spawn(move || {
                data.iter()
                    .enumerate()
                    .map(|(index, (_, _, expected))| {
                        assert_eq!(consume(r.next(), 0, true), crc(expected));
                        let done = Instant::now();
                        duration_ns(done.duration_since(stamps.lock().unwrap()[index]))
                    })
                    .collect::<Vec<_>>()
            }));
        }
        let base = Instant::now();
        for (_, at, e) in data {
            let deadline = base + Duration::from_millis(*at);
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            starts.lock().unwrap().push(Instant::now());
            hub.emit(e.clone());
        }
        consumers
            .into_iter()
            .flat_map(|c| c.join().unwrap())
            .collect::<Vec<_>>()
    });
    let (mut rx, mut seen) = hub.subscribe();
    let mut lag = Vec::new();
    for id in 1..=24 {
        for (_, _, e) in data.iter().cycle().take(530) {
            hub.emit(e.clone());
        }
        hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: id,
            total_found: 0,
        }));
        let t = Instant::now();
        assert!(matches!(rx.poll(), Err(TryRecvError::Lagged(_))));
        let (marks, retained) = hub.cut(&mut rx);
        let replay = marks.missed_since(&seen);
        lag.push(duration_ns(t.elapsed()));
        assert_eq!(retained.len(), 512);
        assert!(
            matches!(replay.last(),Some(CoreEvent::UpdateCheckFinished(r)) if r.total_checked==id)
        );
        seen = marks;
    }
    (span, lag)
}
