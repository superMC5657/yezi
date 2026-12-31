//! Android installation is a separate user decision. Only the core can turn a
//! download into a system request. The native bridge supplies observations.
use super::super::apk_inspection::version_code;
use super::*;
use std::collections::HashSet;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StartInstall {
    pub attempt_id: String,
    pub install_id: String,
    pub previous_install_id: Option<String>,
    pub allow_unverified: bool,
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
}

pub trait ApkInstaller: Send + Sync + 'static {
    fn create(&self, target: InstallTarget) -> impl Future<Output = Result<i32>> + Send;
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
struct ObservedPackage {
    package_name: String,
    version_code: u64,
    version_name: Option<String>,
    signer_sha256: Vec<String>,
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
}

#[derive(Debug, Default, Serialize)]
pub struct InstallSnapshot {
    revision: u64,
    installs: Vec<Install>,
    installed: Vec<Installed>,
}

#[derive(Debug, Serialize)]
struct Installed {
    #[serde(flatten)]
    item: Install,
    version_name: Option<String>,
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
}

impl Receipt {
    fn reserve(state: &AppState, r: &mut Registry, request: StartInstall) -> Result<Self> {
        let task = r
            .tasks
            .iter()
            .find(|t| t.attempt_id == request.attempt_id && t.complete())
            .ok_or(STALE)?;
        if task.status == Status::CompletedUnverified && !request.allow_unverified {
            return Err("unverified");
        }
        let facts = task.facts.as_ref().ok_or(STALE)?;
        let row = Self {
            item: Install {
                attempt_id: request.attempt_id,
                install_id: request.install_id,
                app_id: task.app_id.clone(),
                app_name: task.app_name.clone(),
                package_name: task.package_name.clone(),
                version: task.version.clone(),
                version_code: facts.version_code,
                status: Phase::Preparing,
            },
            session_id: None,
            sha256: task.sha256.clone().ok_or(STALE)?,
            size: task.received,
            release_repo: task.release_repo.clone(),
            version_name: facts.version_name.clone(),
            signer_sha256: facts.signer_sha256.clone(),
            trace: yezi_net::z_log::new_trace_id(),
        };
        if receipts(state)?.iter().any(|prior| {
            prior.item.status == Phase::Installed
                && prior.item.package_name == row.item.package_name
                && prior.item.app_id != row.item.app_id
        }) {
            return Err(STALE);
        }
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
        if !state
            .db()
            .map_err(|_| STORAGE)?
            .save_apk_install(
                &self.item.install_id,
                &serde_json::to_string(self).map_err(|_| STORAGE)?,
                next.active(),
                next == Phase::Installed,
            )
            .map_err(|_| STORAGE)?
        {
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
                        && !actual.signer_sha256.is_empty()
                        && actual.signer_sha256.len() == self.signer_sha256.len()
                        && self.signer_sha256.iter().all(|sig| {
                            actual
                                .signer_sha256
                                .iter()
                                .any(|s| s.eq_ignore_ascii_case(sig))
                        })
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

fn snapshot(state: &AppState, r: &Registry) -> Result<InstallSnapshot> {
    let mut installs = Vec::new();
    let mut installed = Vec::new();
    let mut seen = HashSet::new();
    for row in receipts(state)? {
        let item = row.item;
        if item.status == Phase::Installed && seen.insert(item.package_name.clone()) {
            installed.push(Installed {
                item: item.clone(),
                version_name: row.version_name,
            });
        }
        if r.tasks.iter().any(|t| t.attempt_id == item.attempt_id) {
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
    async fn install_access<T: Send + 'static>(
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
                let mut row = core
                    .install_access(move |s, r| Receipt::reserve(s, r, request))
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
        let bound = row.clone();
        let saved = self
            .install_access(move |state, r| {
                let task = r
                    .tasks
                    .iter()
                    .find(|t| t.attempt_id == bound.item.attempt_id && t.complete())
                    .ok_or(STALE)?;
                task.check_selection(state, &device).map_err(|_| STALE)?;
                // Commit can hand off control before the bridge returns. A durable
                // binding must already exist when the first callback arrives.
                bound.persist(state, r)
            })
            .await;
        if let Err(reason) = saved {
            installer.abandon(row.target()).await;
            return Err(reason);
        }
        installer.commit(row.target()).await
    }

    pub async fn apk_installs(&self, installer: impl ApkInstaller) -> Result<InstallSnapshot> {
        let pending = self
            .install_access(|state, r| {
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
