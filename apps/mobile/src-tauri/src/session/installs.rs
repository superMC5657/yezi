//! Only the core supplies native session targets. No path, Intent or system
//! session identifier is accepted from the WebView.
use super::{Installation, Reply, Session};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    future::Future,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::Duration,
};
use yezi_core::services::{
    ActionTarget, AndroidDevice, ApkInstaller, InstallPreview, InstallReport, InstallRequirements,
    InstallSnapshot, InstallTarget, ManageApk, Managed, PackageReport, StartInstall,
};

const UNKNOWN: &str = "unavailable";

#[derive(Deserialize)]
pub(super) struct InstallSupport {
    pub(super) query: bool,
    pub(super) install: Installation,
    pub(super) uninstall: bool,
}

impl InstallSupport {
    fn require_query(&self) -> Reply<()> {
        self.query.then_some(()).ok_or(UNKNOWN)
    }

    fn require_install(&self) -> Reply<()> {
        // An install also needs an observation of the target package.
        self.require_query()?;
        matches!(self.install, Installation::Global | Installation::Source)
            .then_some(())
            .ok_or(UNKNOWN)
    }
}

#[cfg(target_os = "android")]
pub(super) async fn support(app: tauri::AppHandle) -> Reply<InstallSupport> {
    Android(app).support().await
}

#[derive(Serialize)]
pub(crate) struct Snapshot {
    enabled: bool,
    global_install_permission: bool,
    #[serde(flatten)]
    data: InstallSnapshot,
}

impl Snapshot {
    fn new(support: InstallSupport, data: InstallSnapshot) -> Self {
        Self {
            enabled: support.query,
            global_install_permission: support.install == Installation::Global,
            data,
        }
    }
}

#[derive(Default)]
pub(super) struct Consent {
    prompt: Mutex<Prompt>,
    links: AtomicU64,
    inventory: AtomicU64,
}

#[derive(Default)]
struct Prompt {
    generation: u64,
    ticket: Option<Ticket>,
    settings: Settings,
}

struct Ticket {
    requirements: InstallRequirements,
    attempt: String,
    id: String,
    binding: String,
}

#[derive(Default, PartialEq)]
enum Settings {
    #[default]
    Idle,
    Denied,
    Returning,
}

impl Consent {
    fn begin(&self) -> Reply<u64> {
        let mut prompt = self.prompt.lock().map_err(|_| UNKNOWN)?;
        prompt.generation += 1;
        prompt.ticket = None;
        prompt.settings = Settings::Idle;
        Ok(prompt.generation)
    }

    fn current(&self, generation: u64) -> Reply<std::sync::MutexGuard<'_, Prompt>> {
        let prompt = self.prompt.lock().map_err(|_| UNKNOWN)?;
        (generation == prompt.generation)
            .then_some(prompt)
            .ok_or("stale")
    }

    fn consume(&self, request: &mut StartInstall) -> Reply<u64> {
        let mut prompt = self.prompt.lock().map_err(|_| UNKNOWN)?;
        let ticket = prompt.ticket.as_ref().ok_or("stale")?;
        if ticket.id != request.preview_id || ticket.attempt != request.attempt_id {
            return Err("stale");
        }
        let ticket = prompt.ticket.take().ok_or("stale")?;
        ticket.requirements.check(request)?;
        request.preview_id = ticket.binding;
        prompt.settings = Settings::Idle;
        Ok(prompt.generation)
    }
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Created {
    Session { session_id: i32 },
    Rejected { error: String },
}

trait Transport: Send + Sync + 'static {
    fn invoke(
        &self,
        method: &'static str,
        args: Value,
    ) -> impl Future<Output = Option<Value>> + Send;
}

#[cfg(target_os = "android")]
impl Transport for tauri::AppHandle {
    async fn invoke(&self, method: &'static str, args: Value) -> Option<Value> {
        crate::device::invoke(self, method, args).await
    }
}

struct Android<T>(T);

impl<T: Transport> Android<T> {
    async fn call<R: DeserializeOwned>(
        &self,
        method: &'static str,
        args: impl Serialize,
    ) -> Reply<R> {
        let body = serde_json::to_value(args).map_err(|_| UNKNOWN)?;
        // A missing commit reply does not tell us whether Android accepted
        // the session. Leave that distinction to the core's recovery path.
        let seconds = if method == "stageInstall" { 180 } else { 5 };
        let value = tokio::time::timeout(Duration::from_secs(seconds), self.0.invoke(method, body))
            .await
            .ok()
            .flatten()
            .ok_or(UNKNOWN)?;
        serde_json::from_value(value).map_err(|_| UNKNOWN)
    }

    async fn support(&self) -> Reply<InstallSupport> {
        self.call("installEnabled", json!({})).await
    }

    async fn available(&self, session: &Session) -> Reply<InstallSupport> {
        session.platform().require_apk()?;
        session.running().await?;
        self.support().await
    }

    // Core orders native observations once admitted. A stalled build probe
    // must not let an older request enter Core as the latest observation.
    async fn observation(&self, session: &Session, sequence: &AtomicU64) -> Reply<InstallSupport> {
        let issued = sequence.fetch_add(1, Ordering::Relaxed);
        let result = self.available(session).await;
        if issued.wrapping_add(1) != sequence.load(Ordering::Relaxed) {
            return Err("stale");
        }
        result
    }

    async fn permission(&self) -> Reply<bool> {
        #[derive(Deserialize)]
        struct Permission {
            allowed: bool,
        }
        Ok(self
            .call::<Permission>("installPermission", json!({}))
            .await
            .map_err(|_| "permission_unavailable")?
            .allowed)
    }

    async fn settings(&self, session: &Session) -> Reply<()> {
        let consent = session.consent();
        let generation = consent.prompt.lock().map_err(|_| UNKNOWN)?.generation;
        self.available(session).await?.require_install()?;
        session.running().await?;
        {
            let mut prompt = consent.current(generation)?;
            if prompt.settings != Settings::Denied {
                return Err(UNKNOWN);
            }
            prompt.settings = Settings::Idle;
        }
        self.call::<Value>("installSettings", json!({})).await?;
        session.running().await?;
        consent.current(generation)?.settings = Settings::Returning;
        Ok(())
    }

    async fn on_return(&self, session: &Session) -> Reply<bool> {
        let consent = session.consent();
        let generation = {
            let mut prompt = consent.prompt.lock().map_err(|_| UNKNOWN)?;
            if prompt.settings != Settings::Returning {
                return Err(UNKNOWN);
            }
            // A restored document may supersede a read still in flight.
            prompt.generation += 1;
            prompt.generation
        };
        let result = async {
            self.available(session).await?.require_install()?;
            session.running().await?;
            drop(consent.current(generation)?);
            self.permission().await
        }
        .await;
        consent.current(generation)?.settings = Settings::Idle;
        session.running().await?;
        result
    }

    async fn preview(&self, session: &Session, attempt: String) -> Reply<InstallPreview> {
        let generation = session.consent().begin()?;
        self.available(session).await?.require_install()?;
        let (preview, binding) = session
            .running()
            .await?
            .apk_install_prompt(attempt.clone(), self)
            .await?;
        session.consent().current(generation)?.ticket = Some(Ticket {
            requirements: preview.requirements,
            attempt,
            id: preview.id.clone(),
            binding,
        });
        Ok(preview)
    }

    async fn require_permission(&self, consent: &Consent, generation: u64) -> Reply<()> {
        let allowed = self.permission().await?;
        let mut prompt = consent.current(generation)?;
        if !allowed {
            prompt.settings = Settings::Denied;
            return Err("permission_required");
        }
        Ok(())
    }

    async fn authorize(
        &self,
        session: &Session,
        request: &mut StartInstall,
        device: impl Future<Output = Option<AndroidDevice>>,
    ) -> Reply<(InstallSupport, AndroidDevice)> {
        // Consume before any probe. Denial, a timeout or an overlapping click
        // must never let a previous confirmation through after a later grant.
        let generation = session.consent().consume(request)?;
        let support = self.available(session).await?;
        support.require_install()?;
        self.require_permission(session.consent(), generation)
            .await?;
        let device = device.await.ok_or("device_unknown")?;
        self.require_permission(session.consent(), generation)
            .await?;
        Ok((support, device))
    }

    async fn install(
        self,
        session: &Session,
        mut request: StartInstall,
        device: impl Future<Output = Option<AndroidDevice>>,
        notify: impl FnOnce(),
    ) -> Reply<Snapshot> {
        let (support, device) = self.authorize(session, &mut request, device).await?;
        let result = session
            .running()
            .await?
            .start_apk_install(request, device, self)
            .await;
        notify();
        Ok(Snapshot::new(support, result?))
    }

    async fn link(&self, session: &Session, app_id: String) -> Reply<Managed> {
        self.observation(session, &session.consent().links)
            .await?
            .require_query()?;
        session
            .running()
            .await?
            .preview_apk_link(app_id, self)
            .await
    }

    async fn manage(&self, session: &Session, request: ManageApk) -> Reply<()> {
        let support = self.available(session).await?;
        support.require_query()?;
        if request.is_uninstall() && !support.uninstall {
            return Err(UNKNOWN);
        }
        session.running().await?.manage_apk(request, self).await
    }

    async fn check(
        self,
        session: &Session,
        device: impl Future<Output = Option<AndroidDevice>>,
    ) -> Reply<()>
    where
        T: Clone,
    {
        session.platform().require_apk()?;
        let core = session.running().await?;
        let guard = Android(self.0.clone());
        core.check_apk_updates(
            async {
                guard.support().await?.require_query()?;
                device.await.ok_or("device_unknown")
            },
            self,
        )
        .await
    }

    async fn read(self, session: &Session) -> Reply<Snapshot> {
        let support = self
            .observation(session, &session.consent().inventory)
            .await?;
        let core = session.running().await?;
        // A browsing build must leave any previous installer receipts alone.
        let data = if support.query {
            core.apk_installs(self).await?
        } else {
            InstallSnapshot::default()
        };
        Ok(Snapshot::new(support, data))
    }
}

impl<T: Transport> ApkInstaller for Android<T> {
    async fn package(&self, name: &str) -> Reply<PackageReport> {
        self.call("queryPackage", json!({"packageName":name})).await
    }

    async fn launch(&self, target: ActionTarget, uninstall: bool) -> Reply<()> {
        #[derive(Deserialize)]
        struct Started {
            started: bool,
        }
        let cmd = if uninstall {
            "uninstallPackage"
        } else {
            "openPackage"
        };
        self.call::<Started>(cmd, target)
            .await?
            .started
            .then_some(())
            .ok_or(UNKNOWN)
    }

    async fn create(&self, target: InstallTarget) -> Reply<i32> {
        match self.call("createInstall", target).await? {
            Created::Session { session_id } if session_id >= 0 => Ok(session_id),
            Created::Rejected { error } => Err(InstallReport::rejection(&error)),
            _ => Err(UNKNOWN),
        }
    }

    async fn stage(&self, target: InstallTarget) -> Reply<()> {
        self.write_session("stageInstall", target, "staged").await
    }

    async fn commit(&self, target: InstallTarget) -> Reply<()> {
        self.write_session("commitInstall", target, "submitted")
            .await
    }

    async fn query(&self, target: InstallTarget) -> Reply<InstallReport> {
        self.call("queryInstall", target).await
    }

    async fn abandon(&self, target: InstallTarget) {
        let _ = self.call::<Value>("abandonInstall", target).await;
    }
}

impl<T: Transport> Android<T> {
    async fn write_session(
        &self,
        method: &'static str,
        target: InstallTarget,
        expected: &str,
    ) -> Reply<()> {
        #[derive(Deserialize)]
        struct Receipt {
            status: String,
        }
        let receipt: Receipt = self.call(method, target).await?;
        match receipt.status.as_str() {
            status if status == expected => Ok(()),
            reason => Err(InstallReport::rejection(reason)),
        }
    }
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn apk_installs(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
) -> Reply<Snapshot> {
    Android(app).read(&session).await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn install_settings(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
) -> Reply<()> {
    Android(app).settings(&session).await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn install_permission(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
) -> Reply<bool> {
    Android(app).on_return(&session).await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn install_apk(
    app: tauri::AppHandle,
    envelope: tauri::ipc::Request<'_>,
    session: tauri::State<'_, Session>,
    request: StartInstall,
) -> Reply<Snapshot> {
    super::downloads::validate_envelope(&envelope)?;
    Android(app.clone())
        .install(
            &session,
            request,
            crate::device::device_info(app.clone()),
            || super::downloads::notify(&app),
        )
        .await
}

#[cfg(target_os = "android")]
#[tauri::command(rename_all = "camelCase")]
pub(crate) async fn preview_apk_link(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
    app_id: String,
) -> Reply<Managed> {
    Android(app).link(&session, app_id).await
}

#[cfg(target_os = "android")]
#[tauri::command(rename_all = "camelCase")]
pub(crate) async fn preview_apk_install(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
    attempt_id: String,
) -> Reply<InstallPreview> {
    Android(app).preview(&session, attempt_id).await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn manage_apk(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
    envelope: tauri::ipc::Request<'_>,
    request: ManageApk,
) -> Reply<()> {
    super::downloads::validate_envelope(&envelope)?;
    Android(app.clone()).manage(&session, request).await?;
    super::downloads::notify(&app);
    Ok(())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn check_apk_updates(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
) -> Reply<()> {
    let result = Android(app.clone())
        .check(&session, crate::device::device_info(app.clone()))
        .await;
    super::downloads::notify(&app);
    result
}

#[cfg(test)]
mod tests;
