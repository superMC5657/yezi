//! Local diagnostics only. See ADR-0041 for the measured boundaries.
use std::hint::black_box;
use std::mem::size_of;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::broadcast;
use yezi_core::db::UpdateCheckRow;
use yezi_core::event_stream::{BridgedEvent, CoreEventStream, StreamEvent};
use yezi_core::events::{CoreEvent, EventHub, UpdateCheckFinished};
use yezi_core::icons::IconReadyPayload;
use yezi_core::models::{
    DownloadProgressEventExt, DownloadProgressPayload, DownloadState, ReleaseTarget,
    SharedUpdateItem, UpdateItem,
};
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

fn update() -> UpdateItem {
    let assets = (0..64)
        .map(|i| (format!("tool-{i}.zip"), format!("asset-id-{i}")))
        .collect();
    UpdateItem {
        app_id: "org/tool".into(),
        app_name: "Tool".into(),
        current_version: "1.0.0".into(),
        latest_version: "2.0.0".into(),
        changelog: "x".repeat(32 * 1024),
        icon: None,
        icon_bg: None,
        release_target: Some(
            ReleaseTarget {
                app_id: "org/tool".into(),
                repo: "org/releases".into(),
                id: "42".into(),
                tag: "2.0.0".into(),
                candidates: Some(assets),
                digests: Default::default(),
                assets: None,
                default_asset: None,
            }
            .into(),
        ),
    }
}

fn median(label: &str, count: u32, mut run: impl FnMut()) {
    run();
    let mut samples = [0; 7];
    for sample in &mut samples {
        let start = Instant::now();
        for _ in 0..count {
            run();
        }
        *sample = start.elapsed().as_nanos() / u128::from(count);
    }
    samples.sort_unstable();
    println!("{label:36} {:>9} ns/op", samples[3]);
}

// The producer keeps its candidate until commit. All three variants start at this fork.
fn fanout<T: Clone>(label: &str, n: usize, wrap: impl Fn(&SharedUpdateItem) -> T) {
    let (tx, _) = broadcast::channel(8);
    let mut readers: Vec<_> = (0..n).map(|_| tx.subscribe()).collect();
    let item = Arc::new(update());
    median(label, 500, || {
        assert!(tx.send(wrap(&item)).is_ok());
        for rx in &mut readers {
            black_box(rx.try_recv().unwrap());
        }
    });
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    println!(
        "bytes: target={} item={} row={} icon={} progress={} event={} delivery={} bridge={} ring payload={}",
        size_of::<ReleaseTarget>(), size_of::<UpdateItem>(), size_of::<UpdateCheckRow>(), size_of::<IconReadyPayload>(),
        size_of::<DownloadProgressPayload>(), size_of::<CoreEvent>(), size_of::<StreamEvent>(), size_of::<BridgedEvent>(),
        EventHub::DEFAULT_CAPACITY * size_of::<CoreEvent>()
    );
    let home = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
    opts.data_dir = Some(home.path().join("data"));
    opts.cache_dir = Some(home.path().join("cache"));
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    let core = CoreRuntime::bootstrap(opts).unwrap();
    let candidate = || UpdateCheckRow {
        item: Arc::new(update()),
        checked_at: 1,
        has_update: true,
        build_changed: None,
        published_at: None,
    };
    let row = candidate();
    let item = &row.item;
    let progress = DownloadProgressPayload {
        task_id: item.app_id.clone(),
        attempt_id: Some(1),
        downloaded_bytes: 1,
        total_bytes: 2,
        speed_bytes_per_sec: 1024,
        state: DownloadState::Downloading,
        message: None,
        file_name: Some("tool.zip".into()),
    };
    for n in [1, 4] {
        println!("{n} subscriber(s)");
        fanout("broadcast / value", n, |item| item.as_ref().clone());
        fanout("broadcast / Box", n, |item| Box::new(item.as_ref().clone()));
        fanout("broadcast / Arc", n, Arc::clone);
        let hub = EventHub::default();
        let mut readers: Vec<_> = (0..n)
            .map(|_| CoreEventStream::from_hub(core.clone(), &hub))
            .collect();
        median("registry + hub + stream / progress", 5000, || {
            let frame = progress.clone();
            core.state.downloads.record_progress(&frame);
            frame.emit(&hub);
            for reader in &mut readers {
                black_box(reader.try_event().unwrap());
            }
        });
        median("row + hub + stream / shared update", 5000, || {
            hub.emit(CoreEvent::UpdateItemFound(Arc::clone(item)));
            for reader in &mut readers {
                black_box(reader.try_event().unwrap());
            }
        });
    }

    let hub = EventHub::new(32);
    let mut ipc = CoreEventStream::from_hub(core.clone(), &hub);
    median("hub + stream + JSON / update", 500, || {
        hub.emit(CoreEvent::UpdateItemFound(Arc::clone(item)));
        let CoreEvent::UpdateItemFound(row) = ipc.try_event().unwrap().event else {
            unreachable!()
        };
        black_box(serde_json::to_vec(row.as_ref()).unwrap());
    });
    drop(ipc);

    // Exercise the actual snapshot query, including deserialization of the release evidence.
    {
        let db = core.state.db().unwrap();
        db.save_installed_app(&yezi_core::models::InstalledApp {
            app_id: item.app_id.clone(),
            app_name: item.app_name.clone(),
            version: item.current_version.clone(),
            version_source: Default::default(),
            installed_at: 1,
            install_method: "portable_zip".into(),
            install_scope: None,
            install_path: home.path().display().to_string(),
            asset_name: "tool.zip".into(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        })
        .unwrap();
        db.save_update_check(&row).unwrap();
    }
    let mut stream = CoreEventStream::from_hub(core.clone(), &hub);
    // Fresh input, one real SQLite write and one subscriber, without HTTP or inventory scan.
    median("build + hub + SQLite + stream", 100, || {
        let row = candidate();
        hub.emit(CoreEvent::UpdateItemFound(row.item.clone()));
        core.state.db().unwrap().save_update_check(&row).unwrap();
        let CoreEvent::UpdateItemFound(live) = stream.try_event().unwrap().event else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(&live, &row.item));
        black_box(row.item);
    });
    let mut samples = Vec::new();
    for _ in 0..31 {
        hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: 1,
            total_found: 1,
        }));
        for _ in 0..31 {
            progress.clone().emit(&hub);
        }
        hub.emit(CoreEvent::UpdateItemFound(Arc::clone(item)));
        let start = Instant::now();
        let Some(BridgedEvent::Resync {
            skipped: 1,
            snapshot,
            missed_signals,
        }) = stream.next(|_| {}).await
        else {
            panic!("expected lag")
        };
        assert_eq!(missed_signals.len(), 1);
        assert_eq!(snapshot.downloads.len(), 1);
        assert_eq!(snapshot.cached_updates.as_ref().unwrap().len(), 1);
        assert_eq!(std::iter::from_fn(|| stream.try_event()).count(), 32);
        samples.push(start.elapsed().as_nanos());
    }
    samples.sort_unstable();
    println!(
        "lag + SQLite snapshot + drain 32     {:>9} ns/op",
        samples[15]
    );
    assert!(core.shutdown().await);
}
