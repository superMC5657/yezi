//! Android installation is a separate user decision. Only the core can turn a
//! download into a system request. The native bridge supplies observations.
use super::super::apk_inspection::version_code;
use super::*;
use inventory::{ActionTarget, Expected, Managed, PackageReport};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StartInstall {
    pub attempt_id: String,
    pub install_id: String,
    pub previous_install_id: Option<String>,
    pub allow_unverified: bool,
    pub preview_id: String,
    pub allow_source_change: bool,
}

impl StartInstall {
    pub(super) fn check_digest_consent(&self, unverified: bool) -> Result<()> {
        if unverified && !self.allow_unverified {
            return Err("unverified");
        }
        Ok(())
    }
}

/// Native-only request. Never accept a path, digest or session ID from the UI.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallTarget {
    pub attempt_id: String,
    pub install_id: String,
    pub package_name: String,
    pub session_id: Option<i32>,
    pub sha256: String,
    pub size: u64,
    pub expected: Option<Expected>,
}

pub trait ApkInstaller: Send + Sync + 'static {
    fn package(&self, name: &str) -> impl Future<Output = Result<PackageReport>> + Send;
    fn launch(
        &self,
        target: ActionTarget,
        uninstall: bool,
    ) -> impl Future<Output = Result<()>> + Send;
    fn create(&self, target: InstallTarget) -> impl Future<Output = Result<i32>> + Send;
    fn stage(&self, target: InstallTarget) -> impl Future<Output = Result<()>> + Send;
    fn commit(&self, target: InstallTarget) -> impl Future<Output = Result<()>> + Send;
    fn query(&self, target: InstallTarget) -> impl Future<Output = Result<InstallReport>> + Send;
    fn abandon(&self, target: InstallTarget) -> impl Future<Output = ()> + Send;
}

#[derive(Debug, Deserialize)]
pub struct InstallReport {
    attempt_id: String,
    install_id: String,
    package_name: String,
    session_id: i32,
    status: String,
    installed: Option<ObservedPackage>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ObservedPackage {
    pub(super) package_name: String,
    #[serde(with = "version_code")]
    pub(super) version_code: u64,
    pub(super) version_name: Option<String>,
    pub(super) signer_sha256: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Preparing,
    Submitted,
    Pending,
    Unknown,
    Installed,
    Cancelled,
    Denied,
    Conflict,
    NoSpace,
    Failed,
    FileChanged,
}

impl Phase {
    fn active(self) -> bool {
        matches!(
            self,
            Self::Preparing | Self::Submitted | Self::Pending | Self::Unknown
        )
    }

    fn failure(reason: &str) -> Self {
        rejection(reason).1
    }
}

fn rejection(reason: &str) -> (&'static str, Phase) {
    match reason {
        "cancelled" => ("cancelled", Phase::Cancelled),
        "denied" | "permission_required" => ("denied", Phase::Denied),
        "conflict" => ("conflict", Phase::Conflict),
        "no_space" => ("no_space", Phase::NoSpace),
        "failed" => ("failed", Phase::Failed),
        "file_changed" => ("file_changed", Phase::FileChanged),
        _ => ("unavailable", Phase::Unknown),
    }
}

impl InstallReport {
    pub fn rejection(reason: &str) -> &'static str {
        rejection(reason).0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Install {
    attempt_id: String,
    install_id: String,
    app_id: String,
    #[serde(default)]
    app_name: String,
    package_name: String,
    version: String,
    #[serde(with = "version_code")]
    version_code: u64,
    status: Phase,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    can_redownload: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct InstallSnapshot {
    revision: u64,
    installs: Vec<Install>,
    installed: Vec<Managed>,
}

// A confirmed row is also the durable association with the source project.
// Keep evidence independently of the next download or the release cache TTL.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Receipt {
    item: Install,
    session_id: Option<i32>,
    sha256: String,
    size: u64,
    release_repo: String,
    version_name: Option<String>,
    signer_sha256: Vec<String>,
    #[serde(default = "yezi_net::z_log::new_trace_id")]
    trace: String,
    #[serde(default)]
    expected: Option<Expected>,
    #[serde(default)]
    release_id: Option<String>,
}

impl Receipt {
    fn managed(&self) -> Managed {
        let item = &self.item;
        Managed {
            id: item.install_id.clone(),
            app_id: item.app_id.clone(),
            app_name: item.app_name.clone(),
            package_name: item.package_name.clone(),
            release_repo: self.release_repo.clone(),
            origin: inventory::Origin::Yezi,
            visibility: inventory::Visibility::Confirmed,
            version: item.version.clone(),
            release_id: self.release_id.clone(),
            version_code: item.version_code,
            version_name: self.version_name.clone(),
            signer_sha256: self.signer_sha256.clone(),
            update: None,
        }
    }

    fn reserve(
        state: &AppState,
        r: &mut Registry,
        request: StartInstall,
        report: PackageReport,
    ) -> Result<Self> {
        let task = r.completed_task(&request.attempt_id)?;
        request.check_digest_consent(task.status == Status::CompletedUnverified)?;
        let facts = task.facts.as_ref().ok_or(STALE)?;
        let prior = receipts(state)?
            .into_iter()
            .find(|p| p.item.attempt_id == request.attempt_id);
        if prior.as_ref().map(|p| &p.item.install_id) != request.previous_install_id.as_ref()
            || prior.is_some_and(|p| {
                p.item.status.active()
                    || p.item.status == Phase::Installed
                    || p.item.install_id == request.install_id
            })
        {
            return Err("already_started");
        }
        let preview = inventory::preview(state, task, report)?;
        if request.preview_id != preview.id {
            return Err("stale");
        }
        preview.requirements.check(&request)?;
        let previous = preview.previous.as_ref();
        let row = Self {
            expected: previous.map(Managed::expected),
            release_id: None,
            item: Install {
                attempt_id: request.attempt_id,
                install_id: request.install_id,
                app_id: task.app_id.clone(),
                app_name: task.app_name.clone(),
                package_name: task.package_name.clone(),
                version: task.version.clone(),
                version_code: facts.version_code,
                status: Phase::Preparing,
                can_redownload: false,
            },
            session_id: None,
            sha256: task.sha256.clone().ok_or(STALE)?,
            size: task.received,
            release_repo: task.release_repo.clone(),
            version_name: facts.version_name.clone(),
            signer_sha256: facts.signer_sha256.clone(),
            trace: yezi_net::z_log::new_trace_id(),
        };
        if !state
            .db()
            .map_err(|_| STORAGE)?
            .begin_apk_install(
                &row.item.attempt_id,
                &row.item.install_id,
                request.previous_install_id.as_deref(),
                &row.item.package_name,
                &serde_json::to_string(&row).map_err(|_| STORAGE)?,
            )
            .map_err(|_| STORAGE)?
        {
            return Err("already_started");
        }
        row.log("apk_started");
        r.submitting.insert(row.item.install_id.clone());
        r.revision += 1;
        Ok(row)
    }

    fn log(&self, name: &'static str) {
        let mut event = yezi_net::z_log::WideEvent::new("installer", name);
        event.field("t", &self.trace);
        event.field("status", format!("{:?}", self.item.status));
        event.info();
    }

    fn target(&self) -> InstallTarget {
        InstallTarget {
            attempt_id: self.item.attempt_id.clone(),
            install_id: self.item.install_id.clone(),
            package_name: self.item.package_name.clone(),
            session_id: self.session_id,
            sha256: self.sha256.clone(),
            size: self.size,
            expected: self.expected.clone(),
        }
    }

    fn apply(&mut self, state: &AppState, r: &mut Registry, next: Phase) -> Result<()> {
        if !self.item.status.active() || next == self.item.status {
            return Ok(());
        }
        self.item.status = next;
        self.persist(state, r)?;
        if !next.active() {
            self.log("apk_finished");
        }
        if next == Phase::FileChanged {
            if let Some(task) = r
                .tasks
                .iter_mut()
                .find(|t| t.attempt_id == self.item.attempt_id)
            {
                task.fail("file_changed");
                registry::discard(&registry::root(state).join(&task.attempt_id));
                registry::save(state, task)?;
            }
        }
        Ok(())
    }

    fn persist(&self, state: &AppState, r: &mut Registry) -> Result<()> {
        let next = self.item.status;
        let db = state.db().map_err(|_| STORAGE)?;
        let evidence = if next == Phase::Installed {
            Some(serde_json::to_string(&self.managed()).map_err(|_| STORAGE)?)
        } else {
            None
        };
        let body = serde_json::to_string(self).map_err(|_| STORAGE)?;
        let changed = db
            .with_immediate_transaction(|| {
                let changed = db.save_apk_install(
                    &self.item.install_id,
                    &body,
                    next.active(),
                    next == Phase::Installed,
                )?;
                if let (true, Some(json)) = (changed, evidence) {
                    db.set_apk_inventory(&self.item.package_name, Some(&json))?;
                }
                Ok(changed)
            })
            .map_err(|_| STORAGE)?;
        if !changed {
            return Err(STALE);
        }
        r.revision += 1;
        Ok(())
    }

    fn observed(&self, report: InstallReport) -> Phase {
        let item = &self.item;
        if report.attempt_id != item.attempt_id
            || report.install_id != item.install_id
            || report.package_name != item.package_name
            || Some(report.session_id) != self.session_id
        {
            return item.status;
        }
        match report.status.as_str() {
            "pending" => Phase::Pending,
            "submitted" if item.status == Phase::Pending => Phase::Pending,
            "submitted" => Phase::Submitted,
            "success" => {
                // A package might already have been present before this session.
                // Neither a matching package nor a success broadcast suffices alone.
                if report.installed.is_some_and(|actual| {
                    actual.package_name == item.package_name
                        && actual.version_code == item.version_code
                        && actual.version_name == self.version_name
                        && inventory::same_signers(&actual.signer_sha256, &self.signer_sha256)
                }) {
                    Phase::Installed
                } else {
                    Phase::Unknown
                }
            }
            other => Phase::failure(other),
        }
    }
}

pub(super) fn legacy(body: &str) -> Result<Managed> {
    let row: Receipt = serde_json::from_str(body).map_err(|_| STORAGE)?;
    if row.item.status != Phase::Installed {
        return Err(STORAGE);
    }
    Ok(row.managed())
}

pub(super) fn idle(state: &AppState, app: &str, package: &str) -> Result<()> {
    if state
        .db()
        .map_err(|_| STORAGE)?
        .active_apk_install(app, package)
        .map_err(|_| STORAGE)?
    {
        return Err("already_started");
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingVersion {
    Waiting(u64),
    Unknown(u64),
}

pub(super) fn pending_versions(
    state: &AppState,
) -> Result<std::collections::HashMap<String, PendingVersion>> {
    Ok(receipts(state)?
        .into_iter()
        .filter(|r| r.item.status.active())
        .map(|r| {
            let version = if r.item.status == Phase::Unknown {
                PendingVersion::Unknown(r.item.version_code)
            } else {
                PendingVersion::Waiting(r.item.version_code)
            };
            (r.item.package_name, version)
        })
        .collect())
}

fn receipts(state: &AppState) -> Result<Vec<Receipt>> {
    state
        .db()
        .map_err(|_| STORAGE)?
        .apk_install_receipts()
        .map_err(|_| STORAGE)?
        .into_iter()
        .map(|text| serde_json::from_str(&text).map_err(|_| STORAGE))
        .collect()
}

pub(super) fn snapshot(state: &AppState, r: &mut Registry) -> Result<InstallSnapshot> {
    let mut installs = Vec::new();
    let mut installed = inventory::managed(state)?;
    for row in &mut installed {
        if updates::revalidate(state, row)? {
            inventory::save(state, row)?;
            r.revision += 1;
        }
    }
    for row in receipts(state)? {
        let mut item = row.item;
        if r.tasks.iter().any(|t| t.attempt_id == item.attempt_id) {
            // The receipt remains terminal. A changed device requires a fresh attempt.
            item.can_redownload = item.status == Phase::Installed
                && installed
                    .iter()
                    .find(|app| app.package_name == item.package_name || app.app_id == item.app_id)
                    .is_none_or(|app| {
                        app.package_name == item.package_name
                            && app.app_id == item.app_id
                            && (app.visibility == inventory::Visibility::Removed
                                || (app.visibility == inventory::Visibility::Confirmed
                                    && app.version_code < item.version_code
                                    && inventory::same_signers(
                                        &app.signer_sha256,
                                        &row.signer_sha256,
                                    )))
                    });
            installs.push(item);
        }
    }
    Ok(InstallSnapshot {
        revision: r.revision,
        installs,
        installed,
    })
}

impl CoreRuntime {
    pub(super) async fn install_access<T: Send + 'static>(
        &self,
        f: impl FnOnce(&AppState, &mut Registry) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let state = self.state.clone();
        self.tokio
            .spawn_blocking(move || Registry::access(&state, |r| f(&state, r)))
            .await
            .map_err(|_| STORAGE)?
    }

    pub async fn start_apk_install(
        self: &Arc<Self>,
        request: StartInstall,
        device: AndroidDevice,
        installer: impl ApkInstaller,
    ) -> Result<InstallSnapshot> {
        if !valid_id(&request.attempt_id) || !valid_id(&request.install_id) {
            return Err(STALE);
        }
        let core = self.clone();
        self.admit_durable()
            .map_err(|_| "unavailable")?
            .spawn(&self.tokio, async move {
                core.recheck_apk(request.attempt_id.clone(), device.clone())
                    .await?;
                let report = core
                    .package_for_attempt(request.attempt_id.clone(), &installer)
                    .await?;
                let mut row = core
                    .install_access(move |s, r| Receipt::reserve(s, r, request, report))
                    .await?;
                let outcome = core.submit_apk(&mut row, device, &installer).await;
                core.install_access(move |state, r| {
                    r.submitting.remove(&row.item.install_id);
                    match outcome {
                        Ok(()) => row.apply(state, r, Phase::Submitted)?,
                        Err(reason)
                            if row.session_id.is_none() || matches!(reason, STALE | STORAGE) =>
                        {
                            let phase = Phase::failure(reason);
                            row.apply(
                                state,
                                r,
                                if phase.active() { Phase::Failed } else { phase },
                            )?;
                            if matches!(reason, STALE | STORAGE) {
                                return Err(reason);
                            }
                        }
                        Err(reason) => row.apply(state, r, Phase::failure(reason))?,
                    }
                    snapshot(state, r)
                })
                .await
            })
            .await
            .map_err(|_| "unavailable")?
    }

    async fn submit_apk(
        &self,
        row: &mut Receipt,
        device: AndroidDevice,
        installer: &impl ApkInstaller,
    ) -> Result<()> {
        let session = match installer.create(row.target()).await {
            Ok(session) if session >= 0 => session,
            result => {
                // A bridge timeout can race a successful create. Abandon by
                // operation identity even when no session ID reached Rust.
                installer.abandon(row.target()).await;
                return Err(result.err().unwrap_or("failed"));
            }
        };
        row.session_id = Some(session);
        let mut bound = row.clone();
        let initial_device = device.clone();
        let saved = self
            .install_access(move |state, r| {
                let task = r.completed_task(&bound.item.attempt_id)?;
                bound.release_id = Some(
                    task.check_selection(state, &initial_device)
                        .map_err(|_| STALE)?,
                );
                // Commit can hand off control before the bridge returns. A durable
                // binding must already exist when the first callback arrives.
                bound.persist(state, r)?;
                Ok(bound.release_id)
            })
            .await;
        match saved {
            Ok(release_id) => row.release_id = release_id,
            Err(reason) => {
                installer.abandon(row.target()).await;
                return Err(reason);
            }
        }
        // Copy and fsync may outlive a catalog refresh. A staged session is
        // still unsealed and can be abandoned without asking Android to install.
        if let Err(reason) = installer.stage(row.target()).await {
            installer.abandon(row.target()).await;
            return Err(if Phase::failure(reason).active() {
                "failed"
            } else {
                reason
            });
        }
        let attempt = row.item.attempt_id.clone();
        let release = row.release_id.clone();
        if let Err(reason) = self
            .install_access(move |state, r| {
                let task = r.completed_task(&attempt)?;
                let current = task.check_selection(state, &device).map_err(|_| STALE)?;
                (Some(current) == release).then_some(()).ok_or(STALE)
            })
            .await
        {
            installer.abandon(row.target()).await;
            return Err(reason);
        }
        installer.commit(row.target()).await
    }

    pub async fn apk_installs(&self, installer: impl ApkInstaller) -> Result<InstallSnapshot> {
        let generation = self.reconcile_inventory(&installer).await?;
        let pending = self
            .install_access(move |state, r| {
                if generation != r.observation {
                    return Ok(Vec::new());
                }
                Ok(receipts(state)?
                    .into_iter()
                    .filter(|row| {
                        row.item.status.active() && !r.submitting.contains(&row.item.install_id)
                    })
                    .collect::<Vec<_>>())
            })
            .await?;
        let mut observations = Vec::new();
        for row in pending {
            let next = if row.session_id.is_none() {
                // The process exited during creation, before commit was possible.
                installer.abandon(row.target()).await;
                Phase::Failed
            } else {
                match installer.query(row.target()).await {
                    Ok(report) => row.observed(report),
                    Err(_) => Phase::Unknown,
                }
            };
            observations.push((row.item.install_id, row.item.status, next));
        }
        self.install_access(move |state, r| {
            // An unchanged Unknown phase can span multiple external package changes.
            if generation != r.observation {
                return snapshot(state, r);
            }
            for mut row in receipts(state)? {
                if let Some((_, _, next)) = observations
                    .iter()
                    .find(|(id, prior, _)| *id == row.item.install_id && *prior == row.item.status)
                {
                    row.apply(state, r, *next)?;
                }
            }
            snapshot(state, r)
        })
        .await
    }
}
