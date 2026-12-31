//! Private, foreground APK transfers. The selection is a lookup key only.
//! Neither an IPC receipt nor a completed task authorizes installation.
use super::{catalog_detail::browse::apk, AndroidDevice, ApkFacts};
use crate::{
    models::{ApkChecksum, ReleaseAsset},
    repositories::detail_service,
    runtime::CoreRuntime,
    AppState,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    future::Future,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::watch;
use yezi_net::transfer::{self, PrivateError};

pub(super) mod install;
pub(super) mod inventory;
mod registry;
mod updates;
pub(crate) use registry::Registry;

type Result<T> = std::result::Result<T, &'static str>;
const STALE: &str = "selection_changed";
const STORAGE: &str = "storage_failed";
const UNAVAILABLE: &str = "digest_unavailable";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StartApk {
    app_id: String,
    selection_key: String,
    attempt_id: String,
    previous_attempt_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Downloading,
    Inspecting,
    Cancelled,
    Interrupted,
    Failed,
    Blocked,
    Verified,
    CompletedUnverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Digest {
    Pending,
    Verified,
    CompletedUnverified,
    Mismatch,
    Unavailable,
    Conflict,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Task {
    app_id: String,
    #[serde(default)]
    app_name: String,
    attempt_id: String,
    selection_key: String,
    release_repo: String,
    version: String,
    file_name: String,
    package_name: String,
    status: Status,
    received: u64,
    total: Option<u64>,
    sha256: Option<String>,
    digest: Digest,
    reason: Option<String>,
    facts: Option<ApkFacts>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApkSnapshot {
    revision: u64,
    tasks: Vec<Task>,
}

struct Selection {
    release_id: String,
    app_name: String,
    asset: ReleaseAsset,
    checksum: ApkChecksum,
    package: String,
    repo: String,
    version: String,
}

fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn storage_error(e: io::Error) -> &'static str {
    if e.kind() == io::ErrorKind::StorageFull {
        "no_space"
    } else {
        STORAGE
    }
}

// Read exactly the same TTL-gated detail, original package mapping and device
// projection as the chooser. Never refresh or infer a URL on a stale click.
fn resolve(state: &AppState, app: &str, key: &str, device: &AndroidDevice) -> Result<Selection> {
    if device.system_version.trim().is_empty() || device.abis.is_empty() {
        return Err("device_unknown");
    }
    let detail = detail_service::cached_app_detail(state, app)
        .map_err(|_| STALE)?
        .ok_or(STALE)?;
    let record = detail.release.as_ref().ok_or(STALE)?;
    let choices =
        apk::project(state, app, &record.repo, &detail, device.clone()).map_err(|_| STALE)?;
    let (name, target) = choices.selection(key).ok_or(STALE)?;
    let checksum = record
        .apk_checksums
        .as_ref()
        .and_then(|m| m.get(name))
        .copied()
        .ok_or(UNAVAILABLE)?;
    let asset = detail
        .releases
        .into_iter()
        .find(|a| a.name == name)
        .ok_or(STALE)?;
    Ok(Selection {
        release_id: target.id.clone(),
        app_name: detail.core.name,
        asset,
        checksum,
        package: choices.package_name.clone().ok_or(STALE)?,
        repo: target.repo.clone(),
        version: target.tag.clone(),
    })
}

impl Task {
    fn active(&self) -> bool {
        matches!(self.status, Status::Downloading | Status::Inspecting)
    }

    fn complete(&self) -> bool {
        matches!(self.status, Status::Verified | Status::CompletedUnverified)
    }

    fn fail(&mut self, reason: &str) {
        self.status = match reason {
            STORAGE | "no_space" | "network_failed" => Status::Failed,
            _ => Status::Blocked,
        };
        self.reason = Some(reason.to_owned());
    }

    fn check_facts(&self, device: &AndroidDevice) -> Result<()> {
        let facts = self.facts.as_ref().ok_or("invalid_apk")?;
        facts
            .check(Some(&self.package_name))
            .map_err(|block| block.code())?;
        if facts.device_abis != device.abis || facts.system_version != device.system_version {
            return Err(STALE);
        }
        Ok(())
    }

    fn matches_complete_file(&self, dir: &Path) -> bool {
        let path = dir.join("complete.apk");
        dir.symlink_metadata().is_ok_and(|m| m.is_dir())
            && path
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() == self.received && m.len() > 0)
            && transfer::sha256_of_file_blocking(&path)
                .is_ok_and(|(_, hash)| Some(&hash) == self.sha256.as_ref())
    }

    fn transfer_error(&mut self, err: PrivateError) -> &'static str {
        match err {
            PrivateError::Network => "network_failed",
            PrivateError::Storage(e) => storage_error(e),
            PrivateError::Cancelled => "cancelled",
            PrivateError::InvalidDigest => {
                self.digest = Digest::Unavailable;
                UNAVAILABLE
            }
            PrivateError::Mismatch { actual, .. } => {
                self.digest = Digest::Mismatch;
                self.sha256 = Some(actual);
                "digest_mismatch"
            }
        }
    }
}

struct Attempt {
    state: Arc<AppState>,
    task: Task,
    device: AndroidDevice,
    dir: PathBuf,
    stop: watch::Receiver<bool>,
    trace: String,
    started: std::time::Instant,
}

impl Attempt {
    async fn run<F: Future<Output = Option<ApkFacts>>>(
        &mut self,
        selection: Selection,
        inspect: impl FnOnce(String) -> F,
        notify: &impl Fn(),
    ) -> Result<()> {
        let asset = selection.asset;
        match (selection.checksum, &asset.sha256) {
            (ApkChecksum::Available, Some(_)) | (ApkChecksum::Absent, None) => {}
            (ApkChecksum::Conflict, _) => {
                self.task.digest = Digest::Conflict;
                return Err("digest_conflict");
            }
            _ => {
                self.task.digest = Digest::Unavailable;
                return Err(UNAVAILABLE);
            }
        }
        let part = self.dir.join("transfer.part");
        let candidate = self.dir.join("candidate.apk");
        let id = &self.task.attempt_id;
        let result = self
            .state
            .scope(transfer::download_private(
                &asset,
                &self.state.mirror,
                &part,
                self.stop.clone(),
                |received, total, _| {
                    if Registry::progress(&self.state, id, received, total) {
                        notify();
                    }
                },
            ))
            .await;
        let (size, sha) = result.map_err(|err| self.task.transfer_error(err))?;
        if size == 0 || (asset.size_bytes > 0 && size != asset.size_bytes) {
            return Err("network_failed");
        }
        self.task.received = size;
        self.task.total = Some(size);
        self.task.sha256 = Some(sha);
        self.task.digest = if asset.sha256.is_some() {
            Digest::Verified
        } else {
            Digest::CompletedUnverified
        };
        self.task.status = Status::Inspecting;
        if *self.stop.borrow() {
            return Err("cancelled");
        }
        fs::rename(part, &candidate).map_err(storage_error)?;
        if !Registry::inspecting(&self.state, &self.task) {
            return Err("cancelled");
        }
        notify();
        self.task.facts = tokio::select! {
            biased;
            _ = transfer::wait_cancelled(Some(&mut self.stop)) => return Err("cancelled"),
            result = inspect(self.task.attempt_id.clone()) => result,
        };
        self.task.check_facts(&self.device)?;
        let hash = transfer::sha256_of_file_cancellable(&candidate, Some(self.stop.clone())).await;
        if !hash.is_ok_and(|(bytes, sha)| bytes == size && Some(sha) == self.task.sha256) {
            return Err("file_changed");
        }
        Ok(())
    }

    fn finish(mut self, result: Result<()>) {
        let result = result.and_then(|_| {
            resolve(
                &self.state,
                &self.task.app_id,
                &self.task.selection_key,
                &self.device,
            )?;
            fs::rename(
                self.dir.join("candidate.apk"),
                self.dir.join("complete.apk"),
            )
            .map_err(storage_error)
        });
        match result {
            Err("cancelled") => self.task.status = Status::Cancelled,
            Err(reason) => self.task.fail(reason),
            Ok(()) => {
                self.task.status = if self.task.digest == Digest::Verified {
                    Status::Verified
                } else {
                    Status::CompletedUnverified
                }
            }
        }
        Registry::finish(&self.state, &mut self.task);
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        // Includes runtime shutdown, a dropped bridge call or an unwinding worker.
        if self.task.active() {
            self.task.status = Status::Interrupted;
            Registry::finish(&self.state, &mut self.task);
        }
        let cancelled = *self.stop.borrow();
        let mut event =
            yezi_net::z_log::WideEvent::new("download", "apk_finished").with_started(self.started);
        event.field("t", &self.trace);
        if cancelled && self.task.digest != Digest::Mismatch {
            event.field("result", "cancelled");
            event.info();
        } else if let Some(reason) = &self.task.reason {
            event.field("reason", reason);
            event.warn();
        } else {
            event.field("result", format_args!("{:?}", self.task.status));
            event.info();
        }
        if !self.task.complete() || cancelled {
            registry::discard(&self.dir);
        }
    }
}

impl CoreRuntime {
    pub async fn apk_downloads(&self) -> Result<ApkSnapshot> {
        let state = self.state.clone();
        self.tokio
            .spawn_blocking(move || Registry::access(&state, |r| Ok(r.snapshot())))
            .await
            .map_err(|_| STORAGE)?
    }

    pub async fn cancel_apk_download(&self, id: String) -> Result<ApkSnapshot> {
        if !valid_id(&id) {
            return Err(STALE);
        }
        let state = self.state.clone();
        self.tokio
            .spawn_blocking(move || {
                Registry::access(&state, |r| {
                    r.cancel(&state, &id);
                    Ok(r.snapshot())
                })
            })
            .await
            .map_err(|_| STORAGE)?
    }

    pub async fn start_apk_download<F>(
        self: &Arc<Self>,
        request: StartApk,
        device: AndroidDevice,
        inspect: impl FnOnce(String) -> F + Send + 'static,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<ApkSnapshot>
    where
        F: Future<Output = Option<ApkFacts>> + Send + 'static,
    {
        let core = self.clone();
        self.tokio
            .spawn_blocking(move || {
                let (mut attempt, selected, snapshot) =
                    Registry::access(&core.state, |r| r.begin(&core.state, request, device))?;
                if !core.spawn_observer(Box::pin(async move {
                    notify();
                    let result = attempt.run(selected, inspect, &notify).await;
                    let _ = tokio::task::spawn_blocking(move || attempt.finish(result)).await;
                    notify();
                })) {
                    return Err("session_stopped");
                }
                Ok(snapshot)
            })
            .await
            .map_err(|_| STORAGE)?
    }

    /// Recheck at the next user decision. A historical success is only a receipt.
    pub async fn recheck_apk(&self, id: String, device: AndroidDevice) -> Result<ApkSnapshot> {
        let state = self.state.clone();
        self.tokio
            .spawn_blocking(move || Registry::recheck(&state, &id, device))
            .await
            .map_err(|_| STORAGE)?
    }
}

#[cfg(test)]
mod tests;
