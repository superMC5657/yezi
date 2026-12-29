//! Translate the shared recovery stream into backwards-compatible WebView events.
use crate::icon_codec::{self, AssetPresenter, AssetScope};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};
use tauri::{AppHandle, Emitter};
use yezi_core::event_stream::{BridgedEvent, CoreEventStream};
use yezi_core::events::CoreEvent;
use yezi_core::icons::{IconFetchCtx, IconReadyPayload};
use yezi_core::models::{SharedUpdateItem, UpdateItem};
use yezi_core::runtime::{CoreRuntime, RuntimeSnapshot};

/// 与 Tauri Web 前端 `src/services/iconStore.ts` 对齐的 `yezi://icon-ready` 事件载荷
/// （`icon` 为远端 URL，前端经 `admitIconHit` 按 level 优先级决定是否采纳）。
#[derive(Debug, Clone, Serialize)]
struct TauriIconReadyPayload<'a> {
    id: String,
    icon: &'a str,
    level: i32,
    via: String,
    context: IconFetchCtx,
    #[serde(skip_serializing_if = "Option::is_none")]
    local_url: Option<String>,
}

const MAX_PENDING_ICONS: usize = 16;
const ICON_READY_EVENT: &str = "yezi://icon-ready";

fn emit_icon<R: tauri::Runtime>(
    handle: &AppHandle<R>,
    event: IconReadyPayload,
    local_url: Option<String>,
) {
    let url = event.url.trim();
    if !url.is_empty() {
        let _ = handle.emit(
            ICON_READY_EVENT,
            TauriIconReadyPayload {
                id: event.id,
                icon: url,
                level: event.level,
                via: event.via,
                context: event.context,
                local_url,
            },
        );
    }
}

#[derive(Default)]
struct IconQueue {
    pending: VecDeque<(u64, IconReadyPayload)>,
    ticket: u64,
    running: bool,
}

/// One off-thread projector; the core event pump never waits for disk.
/// Before a non-icon event/resync or on saturation, emit unprojected icons in
/// original order via the legacy path. The worker cannot emit a flushed ticket.
#[derive(Clone)]
struct IconForwarder {
    presenter: AssetPresenter,
    queue: Arc<Mutex<IconQueue>>,
    owner: Weak<CoreRuntime>,
}

impl IconForwarder {
    fn new(presenter: AssetPresenter, owner: &Arc<CoreRuntime>) -> Self {
        Self {
            presenter,
            queue: Arc::default(),
            owner: Arc::downgrade(owner),
        }
    }

    fn flush<R: tauri::Runtime>(&self, handle: &AppHandle<R>) {
        if !self.presenter.uses_protocol() {
            return;
        }
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        Self::flush_locked(&mut queue, handle);
    }

    fn flush_locked<R: tauri::Runtime>(queue: &mut IconQueue, handle: &AppHandle<R>) {
        for (_, event) in queue.pending.drain(..) {
            emit_icon(handle, event, None);
        }
    }

    fn push<R: tauri::Runtime>(&self, handle: &AppHandle<R>, event: IconReadyPayload) {
        if event.url.trim().is_empty() {
            return;
        }
        if !self.presenter.uses_protocol() || event.path.as_os_str().is_empty() {
            self.flush(handle);
            emit_icon(handle, event, None);
            return;
        }
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if queue.pending.len() >= MAX_PENDING_ICONS {
            Self::flush_locked(&mut queue, handle);
            emit_icon(handle, event, None);
            return;
        }
        queue.ticket += 1;
        let ticket = queue.ticket;
        queue.pending.push_back((ticket, event));
        if queue.running {
            return;
        }
        queue.running = true;
        drop(queue);
        let worker = self.clone();
        let handle = handle.clone();
        let admitted = self.owner.upgrade().is_some_and(|owner| {
            owner.spawn_observer(async move {
                loop {
                    let next = {
                        let mut queue = worker.queue.lock().unwrap_or_else(|e| e.into_inner());
                        match queue.pending.front() {
                            Some((ticket, event)) => Some((*ticket, event.path.clone())),
                            None => {
                                queue.running = false;
                                None
                            }
                        }
                    };
                    let Some((ticket, path)) = next else {
                        return;
                    };
                    let presenter = worker.presenter.clone();
                    let url = tauri::async_runtime::spawn_blocking(move || {
                        presenter.protocol_url(&path, AssetScope::Icons)
                    })
                    .await
                    .ok()
                    .flatten();
                    let mut queue = worker.queue.lock().unwrap_or_else(|e| e.into_inner());
                    if queue
                        .pending
                        .front()
                        .is_some_and(|(current, _)| *current == ticket)
                    {
                        if let Some((_, event)) = queue.pending.pop_front() {
                            emit_icon(&handle, event, url);
                        }
                    }
                }
            })
        });
        if !admitted {
            let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            queue.pending.clear();
            queue.running = false;
        }
    }
}

/// 将一条核心事件转发为对应的 `yezi://*` Tauri 事件。
async fn forward<R: tauri::Runtime>(
    handle: &AppHandle<R>,
    icons: &IconForwarder,
    event: CoreEvent,
    startup_catalog_token: Option<u64>,
) {
    if !matches!(&event, CoreEvent::IconReady(_)) {
        icons.flush(handle);
    }
    match event {
        CoreEvent::PluginsChanged(revision) => {
            let _ = handle.emit("yezi://plugins-changed", revision);
        }
        CoreEvent::QuotaUpdated(ev) => {
            let _ = handle.emit("yezi://quota-updated", ev);
        }
        CoreEvent::WatchUpdated(ev) => {
            let _ = handle.emit("yezi://watch-updated", ev);
        }
        CoreEvent::OAuthExpired => {
            let _ = handle.emit("yezi://oauth-expired", ());
        }
        CoreEvent::AffinityUpdated => {
            let _ = handle.emit("yezi://affinity-updated", ());
        }
        CoreEvent::CatalogSynced => {
            let _ = handle.emit("yezi://catalog-synced", startup_catalog_token);
        }
        CoreEvent::IconReady(payload) => icons.push(handle, payload),
        CoreEvent::DownloadProgress(payload) => {
            let _ = handle.emit("yezi://download-progress", payload);
        }
        CoreEvent::UpdateCheckProgress(payload) => {
            let _ = handle.emit("yezi://update-check-progress", payload);
        }
        CoreEvent::UpdateItemFound(mut item) => {
            let _ =
                icon_codec::adapt_update_icons(std::slice::from_mut(&mut item), &icons.presenter)
                    .await;
            let _ = handle.emit("yezi://update-item-found", item.as_ref());
        }
        CoreEvent::UpdateCheckFinished(payload) => {
            let _ = handle.emit("yezi://update-check-finished", payload);
        }
    }
}

#[derive(Clone, Serialize)]
struct ResyncPayload {
    pending: bool,
    generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    oauth_user: Option<Option<yezi_core::oauth::OAuthUser>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cached_updates: Option<Vec<SharedUpdateItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host_quotas: Option<Vec<yezi_core::models::HostQuotaEvent>>,
}

async fn emit_resync_snapshot<R: tauri::Runtime>(
    handle: &AppHandle<R>,
    presenter: &AssetPresenter,
    snap: RuntimeSnapshot,
) {
    let _ = handle.emit("yezi://plugins-changed", snap.plugin_revision);
    let mut cached_updates = snap.cached_updates;
    if let Some(items) = &mut cached_updates {
        let _ = icon_codec::adapt_update_icons(items, presenter).await;
    }
    for task in snap.downloads {
        let _ = handle.emit("yezi://download-progress", task.progress);
    }
    // Keep the legacy per-host replay, but publish the authoritative set too:
    // an empty set must clear a missed logout/tombstone.
    for quota in snap.host_quotas.iter().flatten() {
        let _ = handle.emit("yezi://quota-updated", quota);
    }
    for row in cached_updates.iter().flatten() {
        #[derive(Clone, Serialize)]
        struct ReplayItem<'a> {
            #[serde(flatten)]
            item: &'a UpdateItem,
            resync_generation: u64,
        }
        let _ = handle.emit(
            "yezi://update-item-found",
            ReplayItem {
                item: row,
                resync_generation: snap.generation,
            },
        );
    }
    let _ = handle.emit(
        "yezi://resync-snapshot",
        ResyncPayload {
            pending: false,
            generation: snap.generation,
            oauth_user: snap.oauth_user,
            cached_updates,
            host_quotas: snap.host_quotas,
        },
    );
}

/// The optional witness lives inside the real bridge future, not in its
/// caller or the Tauri manager. Production passes the zero-sized unit.
pub fn spawn<R: tauri::Runtime>(
    handle: AppHandle<R>,
    runtime: Arc<CoreRuntime>,
    lifetime: impl Send + 'static,
) -> bool {
    let icons = IconForwarder::new(AssetPresenter::for_app(&handle, &runtime), &runtime);
    let mut stream = CoreEventStream::new(Arc::clone(&runtime));
    let owner = runtime.clone();
    owner.spawn_observer(async move {
        let _lifetime = lifetime;
        let marker_for = |event: &CoreEvent| match event {
            CoreEvent::CatalogSynced => runtime.startup_catalog_sync_token(),
            _ => None,
        };
        while let Some(message) = stream
            .next(|generation| {
                icons.flush(&handle);
                let _ = handle.emit(
                    "yezi://resync-snapshot",
                    ResyncPayload {
                        pending: true,
                        generation,
                        oauth_user: None,
                        host_quotas: None,
                        cached_updates: None,
                    },
                );
            })
            .await
        {
            match message {
                BridgedEvent::Event(delivery) => {
                    if delivery.covered_by_snapshot {
                        continue;
                    }
                    let event = delivery.event;
                    let marker = marker_for(&event);
                    forward(&handle, &icons, event, marker).await;
                }
                BridgedEvent::Resync {
                    skipped,
                    snapshot,
                    missed_signals,
                } => {
                    log::warn!(target: "app", "event bridge lagged skipped={skipped}");
                    emit_resync_snapshot(&handle, &icons.presenter, snapshot).await;
                    for ev in missed_signals {
                        if matches!(ev, CoreEvent::OAuthExpired) {
                            let _ =
                                handle.emit("yezi://oauth-expired", Recovered { recovered: true });
                        } else {
                            let marker = marker_for(&ev);
                            forward(&handle, &icons, ev, marker).await;
                        }
                    }
                }
            }
        }
    })
}

#[derive(Clone, Serialize)]
struct Recovered {
    recovered: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_snapshot_preserves_unknown_versus_confirmed_empty() {
        let unknown = ResyncPayload {
            pending: false,
            generation: 2,
            oauth_user: None,
            host_quotas: None,
            cached_updates: None,
        };
        let value = serde_json::to_value(&unknown).unwrap();
        assert!(value.get("oauth_user").is_none());
        assert!(value.get("cached_updates").is_none());
        assert!(value.get("host_quotas").is_none());
        let empty = ResyncPayload {
            oauth_user: Some(None),
            cached_updates: Some(Vec::new()),
            host_quotas: Some(Vec::new()),
            ..unknown
        };
        assert_eq!(
            serde_json::to_value(empty).unwrap(),
            serde_json::json!({
                "pending": false, "generation": 2, "oauth_user": null, "cached_updates": [], "host_quotas": []
            })
        );
    }
}

#[cfg(test)]
mod icon_event_tests {
    use super::*;
    use crate::icon_codec::AssetRoots;
    use tauri::{
        test::{mock_builder, mock_context, noop_assets},
        Listener,
    };
    use yezi_core::runtime::BootstrapOptions;

    #[test]
    fn recovery_bridge_skips_covered_downloads_and_delivers_the_post_cut_retry() {
        use yezi_core::events::EventHub;
        use yezi_core::models::{DownloadProgressPayload, DownloadState};

        let home = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut opts = BootstrapOptions::new(runtime.handle().clone());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        opts.data_dir = Some(home.path().to_owned());
        let app = mock_builder().build(mock_context(noop_assets())).unwrap();
        runtime.block_on(async {
            let core = CoreRuntime::bootstrap(opts).unwrap();
            let mut progress = DownloadProgressPayload {
                task_id: "ACME/Tool".into(),
                attempt_id: Some(7),
                downloaded_bytes: 42,
                total_bytes: 100,
                speed_bytes_per_sec: 0,
                state: DownloadState::Cancelled,
                message: None,
                file_name: Some("tool.zip".into()),
            };
            core.state.downloads.record_progress(&progress);
            let mut retry = progress.clone();
            retry.attempt_id = Some(8);
            retry.state = DownloadState::Downloading;
            retry.downloaded_bytes = 1;
            let hub = core.events.clone();
            app.listen_any("yezi://resync-snapshot", move |event| {
                let payload: serde_json::Value = serde_json::from_str(event.payload()).unwrap();
                if payload["pending"] == true {
                    hub.emit(CoreEvent::DownloadProgress(retry.clone()));
                    hub.emit(CoreEvent::CatalogSynced);
                }
            });
            let (tx, rx) = std::sync::mpsc::channel();
            app.listen_any("yezi://download-progress", move |event| {
                let p: DownloadProgressPayload = serde_json::from_str(event.payload()).unwrap();
                tx.send((p.attempt_id, p.state, p.downloaded_bytes))
                    .unwrap();
            });
            let (finished, mut done) = tokio::sync::mpsc::unbounded_channel();
            app.listen_any("yezi://catalog-synced", move |_| finished.send(()).unwrap());
            // The current-thread runtime cannot poll the bridge until the first await.
            assert!(spawn(app.handle().clone(), core.clone(), ()));
            for _ in 0..EventHub::DEFAULT_CAPACITY {
                core.events.emit(CoreEvent::AffinityUpdated);
            }
            progress.state = DownloadState::Downloading;
            core.events.emit(CoreEvent::DownloadProgress(progress));
            tokio::time::timeout(std::time::Duration::from_secs(5), done.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                rx.try_iter().collect::<Vec<_>>(),
                [
                    (Some(7), DownloadState::Cancelled, 42),
                    (Some(8), DownloadState::Downloading, 1),
                ]
            );
            assert!(core.shutdown().await);
        });
    }

    #[test]
    fn native_quota_bridge_keeps_fifty_legacy_frames_and_replaces_after_a_missed_clear() {
        let home = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tauri::async_runtime::handle().inner().clone());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        opts.data_dir = Some(home.path().to_path_buf());
        let core = tauri::async_runtime::block_on(async { CoreRuntime::bootstrap(opts).unwrap() });
        let app = mock_builder().build(mock_context(noop_assets())).unwrap();
        let icons = IconForwarder::new(AssetPresenter::for_app(app.handle(), &core), &core);
        let (live, observed) = std::sync::mpsc::channel();
        app.listen_any("yezi://quota-updated", move |event| {
            live.send(serde_json::from_str::<serde_json::Value>(event.payload()).unwrap())
                .unwrap();
        });
        let (snapshots, recovered) = std::sync::mpsc::channel();
        app.listen_any("yezi://resync-snapshot", move |event| {
            snapshots
                .send(serde_json::from_str::<serde_json::Value>(event.payload()).unwrap())
                .unwrap();
        });
        let mut stream = yezi_core::event_stream::CoreEventStream::new(core.clone());
        turns_forward_live_quotas(&core, &app, &icons, &mut stream);
        let rows = observed.try_iter().collect::<Vec<_>>();
        assert_eq!(rows.len(), 50);
        assert_eq!(rows[0]["rate_limit_remaining"], 100);
        assert_eq!(rows[49]["rate_limit_remaining"], 51);
        assert!(
            rows[0].get("revision").is_none(),
            "old wire DTO is unchanged"
        );
        tauri::async_runtime::block_on(async {
            let mut witness = core.events.subscribe();
            core.notify_auth_expired();
            loop {
                if matches!(witness.recv().await, Ok(CoreEvent::OAuthExpired)) {
                    break;
                }
            }
            for _ in 0..yezi_core::events::EventHub::DEFAULT_CAPACITY + 1 {
                core.events.emit(CoreEvent::AffinityUpdated);
            }
            let Some(yezi_core::event_stream::BridgedEvent::Resync { snapshot, .. }) =
                stream.next(|_| {}).await
            else {
                panic!("expected real lag after a missed quota clear");
            };
            emit_resync_snapshot(app.handle(), &icons.presenter, snapshot).await;
        });
        let latest = recovered
            .recv_timeout(std::time::Duration::from_secs(1))
            .unwrap();
        assert_eq!(latest["host_quotas"], serde_json::json!([]));
        assert!(tauri::async_runtime::block_on(core.shutdown()));
    }

    fn turns_forward_live_quotas(
        core: &Arc<CoreRuntime>,
        app: &tauri::App<tauri::test::MockRuntime>,
        icons: &IconForwarder,
        stream: &mut yezi_core::event_stream::CoreEventStream,
    ) {
        tauri::async_runtime::block_on(async {
            let mut headers = Default::default();
            core.notify_rate_limit("github.com", &headers);
            headers.insert("x-ratelimit-limit", "6000".parse().unwrap());
            for left in (51..=100).rev() {
                headers.insert("x-ratelimit-remaining", left.to_string().parse().unwrap());
                core.notify_rate_limit("github.com", &headers);
                let Some(yezi_core::event_stream::BridgedEvent::Event(event)) =
                    stream.next(|_| {}).await
                else {
                    panic!("live quota event missing");
                };
                forward(app.handle(), icons, event.event, None).await;
            }
        });
    }

    fn test_event(path: std::path::PathBuf) -> IconReadyPayload {
        IconReadyPayload {
            id: "fixture/icon".into(),
            path,
            url: "https://example.invalid/icon.png".into(),
            level: 2,
            via: "live".into(),
            context: IconFetchCtx::Search {
                search_id: "active".into(),
                gen: 9,
            },
        }
    }

    fn icon_test_core(home: &std::path::Path) -> Arc<CoreRuntime> {
        let mut opts = BootstrapOptions::new(tauri::async_runtime::handle().inner().clone());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        opts.data_dir = Some(home.join("data"));
        opts.cache_dir = Some(home.join("cache"));
        tauri::async_runtime::block_on(async { CoreRuntime::bootstrap(opts).unwrap() })
    }

    #[test]
    fn plugin_events_send_only_revision_and_recover_after_lag() {
        let home = tempfile::tempdir().unwrap();
        let core = icon_test_core(home.path());
        let app = mock_builder().build(mock_context(noop_assets())).unwrap();
        let icons = IconForwarder::new(AssetPresenter::for_app(app.handle(), &core), &core);
        let (tx, rx) = std::sync::mpsc::channel();
        app.listen_any("yezi://plugins-changed", move |event| {
            tx.send(event.payload().to_owned()).unwrap();
        });
        tauri::async_runtime::block_on(async {
            forward(app.handle(), &icons, CoreEvent::PluginsChanged(3), None).await;
            let mut snapshot = core.resync_snapshot();
            snapshot.plugin_revision = 7;
            emit_resync_snapshot(app.handle(), &icons.presenter, snapshot).await;
            assert!(core.shutdown().await);
        });
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["3", "7"]);
    }

    async fn assert_update_delivery(
        app: &tauri::App<tauri::test::MockRuntime>,
        core: &Arc<CoreRuntime>,
        item: &SharedUpdateItem,
        expected: &UpdateItem,
    ) {
        let icons = IconForwarder::new(AssetPresenter::for_app(app.handle(), core), core);
        let (tx, rx) = std::sync::mpsc::channel();
        for name in ["yezi://update-item-found", "yezi://resync-snapshot"] {
            let tx = tx.clone();
            app.listen_any(name, move |event| {
                tx.send(serde_json::from_str::<serde_json::Value>(event.payload()).unwrap())
                    .unwrap();
            });
        }
        forward(
            app.handle(),
            &icons,
            CoreEvent::UpdateItemFound(item.clone()),
            None,
        )
        .await;
        let mut snapshot = core.resync_snapshot();
        snapshot.cached_updates = Some(vec![item.clone()]);
        let generation = snapshot.generation;
        emit_resync_snapshot(app.handle(), &icons.presenter, snapshot).await;
        let expected = serde_json::to_value(expected).unwrap();
        assert_eq!(rx.try_recv().unwrap(), expected);
        let mut replay = rx.try_recv().unwrap();
        assert_eq!(
            replay.as_object_mut().unwrap().remove("resync_generation"),
            Some(generation.into())
        );
        assert_eq!(replay, expected);
        assert_eq!(rx.try_recv().unwrap()["cached_updates"][0], expected);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn recovery_cancelled_icon_worker_fails_the_command_but_preserves_event_payloads() {
        use tauri::Manager as _;
        let home = tempfile::tempdir().unwrap();
        let core = icon_test_core(home.path());
        let app = mock_builder()
            .manage(core.clone())
            .build(mock_context(noop_assets()))
            .unwrap();
        let dir = core.icons().icons_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.svg");
        std::fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#).unwrap();
        let item = Arc::new(UpdateItem {
            app_id: "acme/tool".into(),
            app_name: "Tool".into(),
            current_version: "1.0.0".into(),
            latest_version: "2.0.0".into(),
            changelog: "notes".into(),
            icon: Some(path.display().to_string()),
            icon_bg: None,
            release_target: None,
        });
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
            db.save_update_check(&yezi_core::db::UpdateCheckRow {
                item: item.clone(),
                has_update: true,
                build_changed: None,
                published_at: None,
                checked_at: 1,
            })
            .unwrap();
        }
        let startup = || crate::commands::get_startup_snapshot(app.state(), app.handle().clone());
        let rows = tauri::async_runtime::block_on(startup())
            .unwrap()
            .cached_updates
            .unwrap();
        assert!(rows[0].icon.as_deref().unwrap().starts_with("data:"));
        // Only the shell's blocking pool is closed. The core still reads the same valid row.
        let closed = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .handle()
            .clone();
        closed.block_on(async {
            assert!(startup().await.is_err());
            assert_update_delivery(&app, &core, &item, &item).await;
        });
        assert!(tauri::async_runtime::block_on(core.shutdown()));
    }

    #[test]
    fn update_icon_adaptation_only_detaches_for_changed_icons() {
        let home = tempfile::tempdir().unwrap();
        let core = icon_test_core(home.path());
        let app = mock_builder().build(mock_context(noop_assets())).unwrap();
        let presenter = AssetPresenter::for_app(app.handle(), &core);
        let mut item: UpdateItem = serde_json::from_value(serde_json::json!({
            "app_id":"acme/app","app_name":"App","current_version":"1",
            "latest_version":"2","changelog":"notes","icon":"https://example.invalid/app.png",
            "release_target": {
                "app_id":"acme/app", "repo":"acme/releases", "id":"42", "tag":"2",
                "candidates":{"app.zip":"asset-id"}, "digests":{"app.zip":"digest"}
            }
        }))
        .unwrap();
        let remote = Arc::new(item.clone());
        let dir = core.icons().icons_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("update.svg");
        std::fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#).unwrap();
        item.icon = Some(path.display().to_string());
        let local = Arc::new(item);
        let missing = Arc::new(UpdateItem {
            icon: Some(dir.join("missing.svg").display().to_string()),
            ..local.as_ref().clone()
        });
        let mut rows = [remote.clone(), local.clone(), missing.clone()];
        tauri::async_runtime::block_on(icon_codec::adapt_update_icons(&mut rows, &presenter))
            .unwrap();
        let [unchanged, changed, fallback] = rows;
        assert!(Arc::ptr_eq(&remote, &unchanged));
        assert!(Arc::ptr_eq(&missing, &fallback));
        assert!(changed.icon.as_deref().unwrap().starts_with("data:"));
        assert_eq!(local.icon.as_deref(), path.to_str());
        assert_eq!(changed.changelog, local.changelog);
        assert!(Arc::ptr_eq(
            changed.release_target.as_ref().unwrap(),
            local.release_target.as_ref().unwrap(),
        ));

        tauri::async_runtime::block_on(async {
            assert_update_delivery(&app, &core, &local, &changed).await;
            assert_eq!(local.icon.as_deref(), path.to_str());
            assert!(core.shutdown().await);
        });
    }

    #[test]
    fn icon_ready_verified_bridge_emits_local_url_while_legacy_does_not() {
        for verified in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let mut opts = BootstrapOptions::new(tauri::async_runtime::handle().inner().clone());
            opts.background_tasks = false;
            opts.init_logger = false;
            opts.register_protocol = false;
            opts.data_dir = Some(home.path().join("data"));
            opts.cache_dir = Some(home.path().join("cache"));
            let core =
                tauri::async_runtime::block_on(async { CoreRuntime::bootstrap(opts).unwrap() });
            let icons = core.icons().icons_dir();
            std::fs::create_dir_all(&icons).unwrap();
            let path = icons.join("fixture.svg");
            std::fs::write(
                &path,
                br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#,
            )
            .unwrap();
            let mut roots =
                AssetRoots::new(core.paths.data_dir.clone(), core.paths.cache_dir.clone());
            if verified {
                roots.activate_verified_fixture();
            }
            let app = mock_builder()
                .manage(Arc::new(roots))
                .build(mock_context(noop_assets()))
                .unwrap();
            let (send, receive) = std::sync::mpsc::channel();
            app.listen_any(ICON_READY_EVENT, move |event| {
                send.send(serde_json::from_str::<serde_json::Value>(event.payload()).unwrap())
                    .unwrap();
            });
            let forwarder = IconForwarder::new(AssetPresenter::for_app(app.handle(), &core), &core);
            tauri::async_runtime::block_on(forward(
                app.handle(),
                &forwarder,
                CoreEvent::IconReady(test_event(path)),
                None,
            ));
            let event = receive
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap();
            assert_eq!(event["icon"], "https://example.invalid/icon.png");
            assert_eq!(event["context"]["gen"], 9);
            if verified {
                assert!(event["local_url"]
                    .as_str()
                    .unwrap()
                    .contains("/icons/fixture.svg?v="));
            } else {
                assert!(event.get("local_url").is_none());
            }
            // An event mentioning a path outside the authorized icon root has
            // no local URL even in verified mode.
            forwarder.push(app.handle(), test_event(home.path().join("outside.svg")));
            let event = receive
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap();
            assert!(event.get("local_url").is_none());
            if verified {
                // Simulate a worker waiting for disk. A non-icon event must
                // progress without waiting and flush older icon frames in order.
                let waiting = IconForwarder::new(forwarder.presenter.clone(), &core);
                waiting.queue.lock().unwrap().running = true;
                for id in ["fixture/first", "fixture/second"] {
                    let mut pending = test_event(icons.join("fixture.svg"));
                    pending.id = id.to_owned();
                    waiting.push(app.handle(), pending);
                }
                tauri::async_runtime::block_on(forward(
                    app.handle(),
                    &waiting,
                    CoreEvent::AffinityUpdated,
                    None,
                ));
                for id in ["fixture/first", "fixture/second"] {
                    let event = receive
                        .recv_timeout(std::time::Duration::from_secs(3))
                        .unwrap();
                    assert_eq!(event["id"], id);
                    assert!(event.get("local_url").is_none());
                }
                assert!(waiting.queue.lock().unwrap().pending.is_empty());
            }
        }
    }
}
