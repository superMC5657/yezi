//! One session belongs to the Tauri application. A WebView only owns its IPC listeners.

mod platform;
use platform::{Capabilities, Directories, Installation, Platform};

pub(crate) mod account;
pub(crate) mod appearance;
pub(crate) mod browse;
pub(crate) mod discover;
pub(crate) mod downloads;
pub(crate) mod exports;
pub(crate) mod installs;
pub(crate) mod network;
pub(crate) mod project;
pub(crate) mod sources;
use sources::SyncReport;

use serde::Serialize;
use std::{future::Future, sync::Arc, time::Duration};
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
#[cfg(target_os = "android")]
pub(super) type SessionState<'a> = tauri::State<'a, Session>;
#[cfg(not(target_os = "android"))]
pub(super) type SessionState<'a> = &'a Session;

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
    #[serde(skip_serializing_if = "Option::is_none")]
    added_at: Option<String>,
    category: String,
    stars: u64,
    cataloged: bool,
    /// Hosting service of the repository, shown while a project is not in the catalog.
    forge: String,
    platforms: Vec<String>,
    platform_state: PlatformState,
    /// Commercial product this app replaces, when that is why it matched the query.
    #[serde(skip_serializing_if = "Option::is_none")]
    alternative: Option<String>,
}

/// An empty platform list means either "confirmed without packages" or "not looked up yet".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlatformState {
    Known,
    None,
    Unknown,
}

impl PlatformState {
    fn of(platforms: &[String], confirmed_other: bool) -> Self {
        match (platforms.is_empty(), confirmed_other) {
            (false, _) => Self::Known,
            (true, true) => Self::None,
            (true, false) => Self::Unknown,
        }
    }
}

impl AppRow {
    fn confirmed(row: AppSummary, confirmed_other: bool) -> Self {
        let mut app = Self::from(row);
        app.platform_state = PlatformState::of(&app.platforms, confirmed_other);
        app
    }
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
            added_at: app.added_at,
            category: app.category,
            stars: app.stars,
            cataloged: app.is_cataloged == Some(true),
            forge: app.forge.unwrap_or_else(|| "github".into()),
            platform_state: PlatformState::of(&app.platforms, false),
            platforms: app.platforms,
            alternative: None,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct Snapshot {
    capabilities: Capabilities,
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

async fn project(core: &CoreRuntime, capabilities: Capabilities) -> Reply<Snapshot> {
    let startup = core
        .startup_snapshot(None)
        .await
        .map_err(|_| "startup_failed")?;
    let catalog = core.catalog();
    let platform = capabilities.platform.key();
    let apps = tokio::task::spawn_blocking(move || {
        catalog.browse_apps("", "", &[platform.into()], 1, PREVIEW_SIZE as u32)
    })
    .await
    .ok()
    .and_then(Result::ok)
    .map(|page| page.items.into_iter().map(AppRow::from).collect());
    Ok(Snapshot {
        capabilities,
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
        online: Option<CatalogReceipt>,
        documents: Option<CatalogReceipt>,
    },
    Stopped,
}

#[derive(Default)]
pub(crate) struct Session {
    phase: Arc<Mutex<Phase>>,
    network: network::Watch,
    platform: Platform,
    consent: installs::Consent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Catalog,
    Account,
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Refresh {
    Startup,
    Reconnect,
    Manual,
    Documents,
}

impl Session {
    fn platform(&self) -> Platform {
        self.platform
    }

    fn consent(&self) -> &installs::Consent {
        &self.consent
    }

    async fn startup(
        &self,
        support: impl Future<Output = Reply<installs::InstallSupport>>,
    ) -> Reply<Snapshot> {
        let core = self.running().await?;
        let capabilities = self.platform().capabilities(support).await;
        let result = project(&core, capabilities).await;
        self.running().await?;
        result
    }

    async fn open_observed<D: Into<Directories> + Send + 'static>(
        &self,
        paths: impl FnOnce() -> Reply<D> + Send + 'static,
        notify: impl Fn(Change) + Send + 'static,
    ) -> Reply<Arc<CoreRuntime>> {
        let mut phase = self.phase.clone().lock_owned().await;
        match &*phase {
            Phase::Running { core, .. } => return Ok(core.clone()),
            Phase::Stopped => return Err(STOPPED),
            Phase::Idle => {}
        }
        // The native directory calls can stall during Activity teardown. A late
        // response must not start a second bootstrap after the user retries.
        let dirs = tokio::time::timeout(Duration::from_secs(3), tokio::task::spawn_blocking(paths))
            .await
            .map_err(|_| NO_STORAGE)?
            .map_err(|_| NO_STORAGE)??;
        let Directories { data, cache, logs } = dirs.into();
        if !data.is_absolute() || !cache.is_absolute() || !logs.is_absolute() {
            return Err(NO_STORAGE);
        }
        // Keep the lock with the database task even when the original WebView disappears.
        let network = self.network.changed.clone();
        tokio::task::spawn_blocking(move || {
            let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
            opts.log_dir = Some(logs);
            opts.data_dir = Some(data);
            opts.cache_dir = Some(cache);
            // The first local snapshot precedes the sole, user-retryable catalog refresh.
            opts.background_tasks = false;
            opts.init_logger = !cfg!(test);
            let core = CoreRuntime::bootstrap_private(opts).map_err(|_| "startup_failed")?;
            let stream = CoreEventStream::new(core.clone());
            if !core.spawn_observer(observe(stream, notify, network)) {
                return Err(STOPPED);
            }
            *phase = Phase::Running {
                core: core.clone(),
                online: None,
                documents: None,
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
        sync: impl FnOnce(Arc<CoreRuntime>, u64) -> F,
    ) -> Reply<SyncReport>
    where
        F: Future<Output = AppResult<SyncCatalogResult>> + Send + 'static,
    {
        let mut receipt = {
            let mut phase = self.phase.lock().await;
            let Phase::Running {
                core,
                online,
                documents,
            } = &mut *phase
            else {
                return Err(STOPPED);
            };
            let documents_only = matches!(reason, Refresh::Documents);
            let refresh = if documents_only { documents } else { online };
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
                    Refresh::Startup => true,
                    Refresh::Reconnect => match &*rx.borrow() {
                        None => true,
                        Some(Ok(report)) => {
                            report.result.failed_sources == 0 && !report.result.all_failed
                        }
                        Some(Err(_)) => false,
                    },
                    Refresh::Manual | Refresh::Documents => rx.borrow().is_none(),
                })
            {
                rx.clone()
            } else {
                let (tx, rx) = watch::channel(None);
                let request = sync(core.clone(), revision);
                if !core.spawn_observer(async move {
                    let outcome = match tokio::time::timeout(deadline, request).await {
                        Err(_) => Err("refresh_timeout"),
                        Ok(Err(_)) => Err("refresh_failed"),
                        Ok(Ok(result)) => Ok(SyncReport {
                            result,
                            source_revision: revision,
                            documents_only,
                        }),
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
        let phase = std::mem::replace(&mut *self.phase.lock().await, Phase::Stopped);
        match phase {
            Phase::Running { core, .. } => core.finish_shell_shutdown().await,
            _ => true,
        }
    }
}

async fn observe(
    mut stream: CoreEventStream,
    notify: impl Fn(Change),
    network: Arc<tokio::sync::Notify>,
) {
    while let Some(message) = stream.next(|_| {}).await {
        match message {
            // Re-read each projection once for signals folded into the recovery fence.
            BridgedEvent::Resync { .. } => {
                network.notify_one();
                notify(Change::Account);
                notify(Change::Catalog);
            }
            BridgedEvent::Event(frame) if matches!(frame.event, CoreEvent::OAuthExpired) => {
                network.notify_one();
                notify(Change::Account);
            }
            BridgedEvent::Event(frame) if matches!(frame.event, CoreEvent::QuotaUpdated(_)) => {
                network.notify_one();
            }
            BridgedEvent::Event(frame) if matches!(frame.event, CoreEvent::CatalogSynced) => {
                notify(Change::Catalog);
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
    let native = app.clone();
    let core = session
        .open_observed(
            move || {
                Ok(Directories::android(
                    paths.app_data_dir().map_err(|_| NO_STORAGE)?,
                    paths.app_cache_dir().map_err(|_| NO_STORAGE)?,
                ))
            },
            move |change| {
                // No data crosses this boundary. A document-scoped signal avoids
                // sending IPC unlisten replies into a new page during a reload.
                if let Some(view) = app.get_webview_window("main") {
                    let _ = view.eval(match change {
                        Change::Catalog => {
                            "window.dispatchEvent(new Event('yezi://catalog-changed'))"
                        }
                        Change::Account => {
                            "window.dispatchEvent(new Event('yezi://account-changed'))"
                        }
                    });
                }
            },
        )
        .await?;
    if session.platform().has_system_proxy() {
        session.network.attach(native.clone(), &core).await;
    }
    session.startup(installs::support(native)).await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn refresh_catalog(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
    reason: Refresh,
) -> Reply<SyncReport> {
    session
        .refresh(
            reason,
            Duration::from_secs(15),
            move |core, revision| async move {
                core.catalog()
                    .sync_with_documents(
                        revision,
                        matches!(reason, Refresh::Manual),
                        matches!(reason, Refresh::Documents),
                        &move |key| Box::pin(sources::read_document(app.clone(), key)),
                    )
                    .await
            },
        )
        .await
}

#[cfg(test)]
async fn snapshot(core: &CoreRuntime) -> Reply<Snapshot> {
    project(
        core,
        Platform::Android
            .capabilities(async { Err("unavailable") })
            .await,
    )
    .await
}

#[cfg(test)]
mod tests;
