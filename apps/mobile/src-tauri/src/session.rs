//! One session belongs to the Tauri application. A WebView only owns its IPC listeners.

pub(crate) mod appearance;
pub(crate) mod browse;
pub(crate) mod downloads;
pub(crate) mod installs;
pub(crate) mod network;
pub(crate) mod sources;
use sources::SyncReport;

use serde::Serialize;
use std::{future::Future, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{watch, Mutex};
use yezi_core::{
    event_stream::{BridgedEvent, CoreEventStream},
    events::CoreEvent,
    models::{AppSummary, HostQuotaEvent, SyncCatalogResult},
    runtime::{BootstrapOptions, CoreRuntime},
    AppResult,
};

const PREVIEW_SIZE: usize = 12;
const STOPPED: &str = "session_stopped";
const NO_STORAGE: &str = "private_storage_unavailable";
type Reply<T> = Result<T, &'static str>;

#[derive(Serialize)]
pub(crate) struct AppRow {
    id: String,
    name: String,
    description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description_en: Option<String>,
    source: String,
    latest_version: String,
    released_at: Option<String>,
    platforms: Vec<String>,
}

impl From<AppSummary> for AppRow {
    fn from(row: AppSummary) -> Self {
        let app = row.core;
        Self {
            id: app.id,
            name: app.name,
            description: app.description,
            description_en: app.description_en,
            source: app.source.unwrap_or_else(|| "unknown".into()),
            latest_version: app.latest_version,
            released_at: app.released_at,
            platforms: app.platforms,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct Snapshot {
    generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    startup_catalog_sync_token: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    apps: Option<Vec<AppRow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    appearance: Option<yezi_core::services::settings::Appearance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host_quotas: Option<Vec<HostQuotaEvent>>,
}

async fn snapshot(core: &CoreRuntime) -> Reply<Snapshot> {
    let startup = core
        .startup_snapshot(None)
        .await
        .map_err(|_| "startup_failed")?;
    let catalog = core.catalog();
    let apps = tokio::task::spawn_blocking(move || {
        catalog.browse_apps("", "", &["android".into()], 1, PREVIEW_SIZE as u32)
    })
    .await
    .ok()
    .and_then(Result::ok)
    .map(|page| page.items.into_iter().map(AppRow::from).collect());
    Ok(Snapshot {
        generation: startup.generation,
        startup_catalog_sync_token: startup.startup_catalog_sync_token,
        appearance: startup
            .settings
            .as_ref()
            .map(yezi_core::services::settings::appearance),
        apps,
        host_quotas: startup.host_quotas,
    })
}

struct CatalogReceipt {
    revision: u64,
    result: watch::Receiver<Option<Reply<SyncReport>>>,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Running {
        core: Arc<CoreRuntime>,
        refresh: Option<CatalogReceipt>,
    },
    Stopped,
}

#[derive(Default)]
pub(crate) struct Session(Arc<Mutex<Phase>>, network::Watch);

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Refresh {
    Startup,
    Reconnect,
    Manual,
    Documents,
}

impl Session {
    async fn open(
        &self,
        paths: impl FnOnce() -> Reply<(PathBuf, PathBuf)> + Send + 'static,
        notify: impl Fn() + Send + 'static,
    ) -> Reply<Arc<CoreRuntime>> {
        let mut phase = self.0.clone().lock_owned().await;
        match &*phase {
            Phase::Running { core, .. } => return Ok(core.clone()),
            Phase::Stopped => return Err(STOPPED),
            Phase::Idle => {}
        }
        // The native directory calls can stall during Activity teardown. A late
        // response must not start a second bootstrap after the user retries.
        let (root, cache) =
            tokio::time::timeout(Duration::from_secs(3), tokio::task::spawn_blocking(paths))
                .await
                .map_err(|_| NO_STORAGE)?
                .map_err(|_| NO_STORAGE)??;
        if !root.is_absolute() || !cache.is_absolute() {
            return Err(NO_STORAGE);
        }
        // Keep the lock with the database task even when the original WebView disappears.
        let network = self.1.changed.clone();
        tokio::task::spawn_blocking(move || {
            let data = root.join("files/yezi");
            let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
            opts.log_dir = Some(data.join("logs"));
            opts.data_dir = Some(data);
            opts.cache_dir = Some(cache.join("yezi"));
            // The first local snapshot precedes the sole, user-retryable catalog refresh.
            opts.background_tasks = false;
            opts.init_logger = !cfg!(test);
            let core = CoreRuntime::bootstrap(opts).map_err(|_| "startup_failed")?;
            let stream = CoreEventStream::new(core.clone());
            if !core.spawn_observer(observe(stream, notify, network)) {
                return Err(STOPPED);
            }
            *phase = Phase::Running {
                core: core.clone(),
                refresh: None,
            };
            Ok(core)
        })
        .await
        .map_err(|_| "startup_failed")?
    }

    // A source edit or import (even A → B → A) invalidates receipts from older lists.
    // Reconnecting can retry a failure without bypassing the core's daily sync policy.
    async fn refresh<F>(
        &self,
        reason: Refresh,
        deadline: Duration,
        sync: impl FnOnce(Arc<CoreRuntime>) -> F,
    ) -> Reply<SyncReport>
    where
        F: Future<Output = AppResult<SyncCatalogResult>> + Send + 'static,
    {
        let mut receipt = {
            let mut phase = self.0.lock().await;
            let Phase::Running { core, refresh } = &mut *phase else {
                return Err(STOPPED);
            };
            let catalog = core.catalog();
            let revision = tokio::task::spawn_blocking(move || catalog.catalog_sources())
                .await
                .map_err(|_| "local_failed")?
                .map_err(|_| "local_failed")?
                .revision;
            if let Some(rx) = refresh
                .as_ref()
                .filter(|prior| prior.revision == revision)
                .map(|prior| &prior.result)
                .filter(|rx| match reason {
                    Refresh::Startup => {
                        !matches!(&*rx.borrow(), Some(Ok(report)) if report.documents_only)
                    }
                    Refresh::Reconnect => match &*rx.borrow() {
                        None => true,
                        Some(Ok(report)) => {
                            !report.documents_only
                                && report.result.failed_sources == 0
                                && !report.result.all_failed
                        }
                        Some(Err(_)) => false,
                    },
                    Refresh::Manual | Refresh::Documents => rx.borrow().is_none(),
                })
            {
                rx.clone()
            } else {
                let (tx, rx) = watch::channel(None);
                let request = sync(core.clone());
                let catalog = core.catalog();
                if !core.spawn_observer(async move {
                    let outcome = match tokio::time::timeout(deadline, request).await {
                        Err(_) => Err("refresh_timeout"),
                        Ok(Err(_)) => Err("refresh_failed"),
                        Ok(Ok(result)) => {
                            if result.updated {
                                catalog.notify_catalog_synced(matches!(
                                    reason,
                                    Refresh::Startup | Refresh::Reconnect
                                ));
                            }
                            Ok(SyncReport {
                                result,
                                source_revision: revision,
                                documents_only: matches!(reason, Refresh::Documents),
                            })
                        }
                    };
                    tx.send_replace(Some(outcome));
                }) {
                    return Err(STOPPED);
                }
                *refresh = Some(CatalogReceipt {
                    revision,
                    result: rx.clone(),
                });
                rx
            }
        };
        let result = receipt
            .wait_for(Option::is_some)
            .await
            .map_err(|_| STOPPED)?;
        result.clone().unwrap_or(Err(STOPPED))
    }

    pub(crate) async fn shutdown(&self) -> bool {
        let phase = std::mem::replace(&mut *self.0.lock().await, Phase::Stopped);
        match phase {
            Phase::Running { core, .. } => core.finish_shell_shutdown().await,
            _ => true,
        }
    }
}

async fn observe(
    mut stream: CoreEventStream,
    notify: impl Fn(),
    network: Arc<tokio::sync::Notify>,
) {
    while let Some(message) = stream.next(|_| {}).await {
        match message {
            // A single invalidation reloads the entire startup projection, including
            // any catalog changes folded into the recovery fence (ADR-0041).
            BridgedEvent::Resync { .. } => {
                network.notify_one();
                notify()
            }
            BridgedEvent::Event(frame)
                if matches!(
                    frame.event,
                    CoreEvent::QuotaUpdated(_) | CoreEvent::OAuthExpired
                ) =>
            {
                network.notify_one();
            }
            BridgedEvent::Event(frame) if matches!(frame.event, CoreEvent::CatalogSynced) => {
                notify()
            }
            _ => {}
        }
    }
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn get_startup_snapshot(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
) -> Reply<Snapshot> {
    use tauri::Manager;
    let paths = app.path().clone();
    let network_app = app.clone();
    let core = session
        .open(
            move || {
                Ok((
                    paths.app_data_dir().map_err(|_| NO_STORAGE)?,
                    paths.app_cache_dir().map_err(|_| NO_STORAGE)?,
                ))
            },
            move || {
                // No data crosses this boundary. A document-scoped signal avoids
                // sending IPC unlisten replies into a new page during a reload.
                if let Some(view) = app.get_webview_window("main") {
                    let _ = view.eval("window.dispatchEvent(new Event('yezi://catalog-changed'))");
                }
            },
        )
        .await?;
    session.1.attach(network_app, &core).await;
    snapshot(&core).await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn refresh_catalog(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
    reason: Refresh,
) -> Reply<SyncReport> {
    session
        .refresh(reason, Duration::from_secs(15), move |core| async move {
            core.catalog()
                .sync_with_documents(
                    matches!(reason, Refresh::Manual),
                    matches!(reason, Refresh::Documents),
                    &move |key| Box::pin(sources::read_document(app.clone(), key)),
                )
                .await
        })
        .await
}

#[cfg(test)]
mod tests;
