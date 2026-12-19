use super::super::{CatalogProjection, CatalogStore};
use super::*;
use arc_swap::ArcSwap;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Barrier, Mutex, RwLock};
use std::time::{Duration, Instant};
use yezi_db::{catalog::StoredCatalogSnapshot, Database};

const OFFICIAL: &str =
    "https://raw.githubusercontent.com/superMC5657/yezi-catalog/main/catalog.json";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Base,
    FullSort,
    Fold,
    Short,
    Swap,
}

impl Mode {
    fn parse(s: &str) -> Self {
        match s {
            "base" => Self::Base,
            "full-sort" => Self::FullSort,
            "fold" => Self::Fold,
            "short" => Self::Short,
            "swap" => Self::Swap,
            _ => panic!("unrecognized mode"),
        }
    }
}

struct Folded {
    name: String,
    id: String,
    owner: String,
    repo: String,
    category: String,
    category_name: String,
    alternatives: Vec<String>,
    aliases: Vec<String>,
    description: String,
    description_en: Option<String>,
}
impl Folded {
    fn new(item: &CatalogItem) -> Self {
        Self {
            name: item.name.to_lowercase(),
            id: item.id.to_lowercase(),
            owner: item.owner.to_lowercase(),
            repo: item.repo.to_lowercase(),
            category: item.category.to_lowercase(),
            category_name: item.category_name.to_lowercase(),
            alternatives: crate::github::alternatives::resolved_alternatives(item)
                .iter()
                .map(|s| s.to_lowercase())
                .collect(),
            aliases: item.aliases.iter().map(|s| s.to_lowercase()).collect(),
            description: item.description.to_lowercase(),
            description_en: item.description_en.as_ref().map(|s| s.to_lowercase()),
        }
    }
    fn is_category(&self, q: &str) -> bool {
        self.category == q || self.category_name == q
    }
    fn score(&self, q: &str) -> i32 {
        if self.name == q || self.id == q {
            SEARCH_SCORE_EXACT_MATCH
        } else if self.name.starts_with(q) {
            SEARCH_SCORE_PREFIX_MATCH
        } else if self.name.contains(q) {
            SEARCH_SCORE_NAME_CONTAINS
        } else if self.alternatives.iter().any(|x| x.contains(q)) {
            SEARCH_SCORE_ALTERNATIVE_MATCH
        } else if self.aliases.iter().any(|x| x.contains(q)) {
            SEARCH_SCORE_ALIAS_CONTAINS
        } else if self.owner.contains(q) || self.repo.contains(q) {
            SEARCH_SCORE_OWNER_OR_REPO_CONTAINS
        } else if q.chars().count() >= 2
            && (self.description.contains(q)
                || self
                    .description_en
                    .as_ref()
                    .is_some_and(|text| text.contains(q)))
        {
            SEARCH_SCORE_DESCRIPTION_CONTAINS
        } else {
            0
        }
    }
}

struct Frame {
    store: CatalogStore,
    fold: Option<Vec<Folded>>,
}
impl Frame {
    fn new(store: CatalogStore, mode: Mode) -> Self {
        let fold = (!matches!(mode, Mode::Base | Mode::FullSort))
            .then(|| store.merged().map(|(item, _)| Folded::new(item)).collect());
        Self { store, fold }
    }
    fn run(&self, request: &Request, mode: Mode) -> Output {
        match request {
            Request::Search(q) => Output::Search(search_on(&self.store, q, self.fold.as_deref())),
            Request::Similar { row, hidden } => Output::Similar(similar_on(
                &self.store,
                &seed(row),
                hidden,
                row["limit"].as_u64().map(|n| n as usize),
                mode == Mode::FullSort,
            )),
        }
    }
}

enum Frames {
    Hold(RwLock<Frame>),
    Short(RwLock<Arc<Frame>>),
    Swap {
        current: ArcSwap<Frame>,
        write_gate: Mutex<()>,
    },
}
impl Frames {
    fn new(frame: Frame, mode: Mode) -> Self {
        match mode {
            Mode::Swap => Self::Swap {
                current: ArcSwap::from_pointee(frame),
                write_gate: Mutex::new(()),
            },
            Mode::Short => Self::Short(RwLock::new(Arc::new(frame))),
            _ => Self::Hold(RwLock::new(frame)),
        }
    }
    fn read<T>(&self, f: impl FnOnce(&Frame) -> T) -> T {
        match self {
            Self::Hold(frame) => f(&frame.read().unwrap()),
            Self::Short(frame) => {
                let held = Arc::clone(&*frame.read().unwrap());
                f(&held)
            }
            Self::Swap { current, .. } => f(&current.load()),
        }
    }
    fn publish(&self, mut fresh: Frame) -> bool {
        match self {
            Self::Hold(frame) => {
                let mut lock = frame.write().unwrap();
                if fresh.store.revision < lock.store.revision {
                    return false;
                }
                fresh.store.generation = lock.store.generation.wrapping_add(1);
                *lock = fresh;
            }
            Self::Short(frame) => {
                let mut lock = frame.write().unwrap();
                if fresh.store.revision < lock.store.revision {
                    return false;
                }
                fresh.store.generation = lock.store.generation.wrapping_add(1);
                *lock = Arc::new(fresh);
            }
            Self::Swap {
                current,
                write_gate,
            } => {
                let _guard = write_gate.lock().unwrap();
                let before = current.load();
                if fresh.store.revision < before.store.revision {
                    return false;
                }
                fresh.store.generation = before.store.generation.wrapping_add(1);
                current.store(Arc::new(fresh));
            }
        }
        true
    }
}

enum Request {
    Search(String),
    Similar { row: Value, hidden: HashSet<String> },
}
enum Output {
    Search(Vec<AppSummary>),
    Similar(SimilarAppsPlan),
}
impl Output {
    fn equality(&self) -> Value {
        match self {
            Output::Search(rows) => serde_json::to_value(rows).unwrap(),
            Output::Similar(plan) => {
                json!({ "target":plan.target_id,"alternatives":plan.target_alternatives,
               "items":plan.items.iter().map(|r|json!([r.app,r.similarity,r.reasons])).collect::<Vec<_>>() })
            }
        }
    }
}
fn seed(raw: &Value) -> SimilarAppSeed<'_> {
    SimilarAppSeed {
        clean_id: raw["id"].as_str().unwrap(),
        name: raw["name"].as_str(),
        owner: None,
        category: raw["category"].as_str(),
        description: None,
        description_en: raw["description_en"].as_str(),
    }
}
struct Inputs {
    official: Vec<CatalogItem>,
    search: Vec<Request>,
    similar: Vec<Request>,
    workers: usize,
    sync: usize,
}
fn init(raw: &Value, db: &Database) -> Inputs {
    let batches: Vec<Vec<CatalogItem>> = serde_json::from_value(raw["remote"].clone()).unwrap();
    let locals: Vec<CatalogItem> = serde_json::from_value(raw["local_collected"].clone()).unwrap();
    db.with_immediate_transaction(|| {
        for (i, items) in batches.iter().enumerate() {
            let url = if i == 0 {
                OFFICIAL.into()
            } else {
                format!("https://fixture.invalid/source{i}.json")
            };
            db.save_catalog_snapshot_in_tx(
                &url,
                &StoredCatalogSnapshot {
                    items: items.clone(),
                    etag: Some("fixed".into()),
                    trusted: i == 0,
                },
            )?;
            for item in items {
                db.upsert_catalog_item_in_tx(item, &url)?;
            }
        }
        for mut item in locals {
            item.license = "MIT".into();
            if item.homepage.is_none() {
                item.homepage = Some("https://fixture.invalid".into());
            }
            db.upsert_custom_app_payload(&item)?;
            db.mark_custom_app_collected(&item.id).unwrap();
        }
        db.bump_catalog_projection_revision_in_tx()
    })
    .unwrap();
    Inputs {
        official: batches.into_iter().next().unwrap(),
        search: raw["search_inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| Request::Search(s.as_str().unwrap().into()))
            .collect(),
        similar: raw["similar_inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| Request::Similar {
                row: row.clone(),
                hidden: serde_json::from_value(row["hidden_ids"].clone()).unwrap(),
            })
            .collect(),
        workers: raw["reader_threads"].as_u64().unwrap() as usize,
        sync: raw["sync_every_queries"].as_u64().unwrap() as usize,
    }
}
fn writer(db: &Database, inputs: &Inputs, serial: usize, mode: Mode) -> Frame {
    let mut item = inputs.official[0].clone();
    item.name = format!("S09 Actual New Revision {serial}");
    item.aliases.push(format!("S09Alias{serial}"));
    item.stars += serial as u64;
    db.with_immediate_transaction(|| {
        db.upsert_catalog_item_in_tx(&item, OFFICIAL)?;
        db.bump_catalog_projection_revision_in_tx()
    })
    .unwrap();
    let CatalogProjection(store) = CatalogService::new_empty().read_projection(db).unwrap();
    Frame::new(store, mode)
}
fn correctness(db: &Database, inputs: &Inputs) {
    let production = CatalogService::new_empty();
    production.sync_from_db(db).unwrap();
    for mode in [
        Mode::Base,
        Mode::FullSort,
        Mode::Fold,
        Mode::Short,
        Mode::Swap,
    ] {
        let CatalogProjection(store) = production.read_projection(db).unwrap();
        let frames = Frames::new(Frame::new(store, mode), mode);
        for request in inputs.search.iter().chain(&inputs.similar) {
            let reference = match request {
                Request::Search(q) => Output::Search(production.search_local_catalog(q)),
                Request::Similar { row, hidden } => Output::Similar(production.find_similar_apps(
                    &seed(row),
                    hidden,
                    row["limit"].as_u64().map(|n| n as usize),
                )),
            };
            assert_eq!(
                reference.equality(),
                frames.read(|view| view.run(request, mode).equality())
            );
        }
        let CatalogProjection(stale) = production.read_projection(db).unwrap();
        let previous = frames.read(|f| f.store.revision);
        let barrier = Barrier::new(2);
        if matches!(mode, Mode::Short | Mode::Swap) {
            std::thread::scope(|scope| {
                let held = scope.spawn(|| {
                    frames.read(|f| {
                        let rev = f.store.revision;
                        let original = f.store.get(&inputs.official[0].id).unwrap().name.clone();
                        barrier.wait();
                        barrier.wait();
                        assert_eq!(f.store.revision, rev);
                        assert_eq!(f.store.get(&inputs.official[0].id).unwrap().name, original);
                    })
                });
                barrier.wait();
                assert!(frames.publish(writer(db, inputs, 11, mode)));
                barrier.wait();
                held.join().unwrap();
            });
        } else {
            assert!(frames.publish(writer(db, inputs, 11, mode)));
        }
        let same_revision_old = Frame::new(stale, mode);
        assert!(!frames.publish(same_revision_old));
        let generation = frames.read(|f| {
            assert!(f.store.revision > previous);
            f.store.generation
        });
        assert_eq!(generation, 1);
        let aborted: rusqlite::Result<()> = db.with_immediate_transaction(|| {
            db.bump_catalog_projection_revision_in_tx()?;
            Err(rusqlite::Error::InvalidQuery)
        });
        assert!(aborted.is_err());
        let CatalogProjection(current) = production.read_projection(db).unwrap();
        assert_eq!(current.revision, frames.read(|f| f.store.revision));
        production.sync_from_db(db).unwrap();
    }
}

fn micros(s: Duration) -> u64 {
    s.as_micros().try_into().unwrap()
}
fn rss() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<u64>()
        .unwrap()
        * 1024
}
#[test]
fn s09_catalog_measure() {
    let Some(p) = std::env::var_os("YEZI_S09_CATALOG_FIXTURE") else {
        return;
    };
    let raw: Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
    let data = intent_db();
    let db = Database::open(data.path().join("catalog.sqlite3")).unwrap();
    let inputs = init(&raw, &db);
    let mode = std::env::var("YEZI_S09_CATALOG_MODE").unwrap();
    if mode == "correct" {
        correctness(&db, &inputs);
        println!("S09={}", json!({"catalog":raw["size"],"correct":true}));
        return;
    }
    let selected = Mode::parse(&mode);
    let CatalogProjection(store) = CatalogService::new_empty().read_projection(&db).unwrap();
    let frames = Frames::new(Frame::new(store, selected), selected);
    let wanted = raw["queries_per_class"].as_u64().unwrap() as usize;
    assert_eq!(wanted * 2 % inputs.sync, 0);
    let cycles = wanted * 2 / inputs.sync;
    let begin = Barrier::new(inputs.workers + 1);
    let finish = Barrier::new(inputs.workers + 1);
    let samples = Mutex::new(Vec::new());
    let mut publishes = Vec::new();
    std::thread::scope(|scope| {
        for lane in 0..inputs.workers {
            let (inputs, frames, begin, finish, samples) =
                (&inputs, &frames, &begin, &finish, &samples);
            scope.spawn(move || {
                let mut local = Vec::new();
                for cycle in 0..cycles {
                    begin.wait();
                    for shift in (lane..inputs.sync).step_by(inputs.workers) {
                        let ordinal = cycle * inputs.sync + shift;
                        let similar = ordinal % 2 == 1;
                        let list = if similar {
                            &inputs.similar
                        } else {
                            &inputs.search
                        };
                        let request = &list[(ordinal / 2) % list.len()];
                        let start = Instant::now();
                        let (output, acquired, revision) = frames.read(|frame| {
                            let acquired = Instant::now();
                            (frame.run(request, selected), acquired, frame.store.revision)
                        });
                        std::hint::black_box(output);
                        local.push((
                            if similar { "similar" } else { "search" },
                            micros(start.elapsed()),
                            micros(acquired.duration_since(start)),
                            revision,
                        ));
                    }
                    finish.wait();
                }
                samples.lock().unwrap().extend(local);
            });
        }
        for cycle in 0..cycles {
            if cycle % 2 != 0 {
                begin.wait();
            }
            let start = Instant::now();
            let frame = writer(&db, &inputs, cycle, selected);
            let prepare = micros(start.elapsed());
            if cycle % 2 == 0 {
                begin.wait();
            }
            let publish = Instant::now();
            assert!(frames.publish(frame));
            let cut = micros(publish.elapsed());
            publishes.push([cut, prepare + cut]);
            finish.wait();
        }
    });
    let rows = samples.into_inner().unwrap();
    assert_eq!(rows.iter().filter(|r| r.0 == "similar").count(), wanted);
    assert_eq!(rows.iter().filter(|r| r.0 == "search").count(), wanted);
    println!(
        "S09={}",
        json!({"catalog":raw["size"],"mode":mode,"rows":rows,"publish":publishes,"rss_bytes":rss()})
    );
}

fn intent_db() -> tempfile::TempDir {
    if let Some(p) = std::env::var_os("YEZI_S09_RUN_HOME") {
        tempfile::tempdir_in(p).unwrap()
    } else {
        tempfile::tempdir().unwrap()
    }
}
