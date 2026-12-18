//! Instance-owned self-update. Shells receive display metadata, never an installer URL, key or path to execute.

use crate::self_update::{
    self, check_for_update_for_channel, current_app_version, download_release_artifact,
    install_verified_update, relaunch_current_app, PendingClientUpdate, TargetPlatform,
};
use crate::AppState;
use serde::Serialize;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::watch;

pub use crate::self_update::{ClientUpdateProgress, InstallOutcome, SelfUpdateError};

#[derive(Debug, Clone, Serialize)]
pub struct ClientUpdateOffer {
    pub id: u32,
    pub version: String,
    pub current_version: String,
    pub notes: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClientUpdateCheck {
    Latest { current_version: &'static str },
    Available(ClientUpdateOffer),
    Ready { version: String },
}

#[derive(Clone)]
pub struct ClientUpdateFacade {
    pub(crate) state: Arc<AppState>,
    pub(crate) tasks: Arc<ClientUpdateTasks>,
    pub(crate) channel: crate::ReleaseChannel,
    pub(crate) data_dir: std::path::PathBuf,
    pub(crate) tokio: tokio::runtime::Handle,
}

#[derive(Default)]
pub(crate) struct ClientUpdateTasks(Mutex<Session>);

#[derive(Default)]
struct Session {
    sequence: u32,
    stage: Stage,
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Checking,
    Available(u32, Arc<PendingClientUpdate>),
    Downloading(u32, watch::Sender<bool>),
    Installing,
    Ready(String),
    RestartRequested(String),
    Restarting,
}

impl ClientUpdateTasks {
    fn lock(&self) -> MutexGuard<'_, Session> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

// An IPC future may be abandoned. Leave a retriable state, or finish the
// already-committed installer handoff inside the blocking worker.
struct Completion {
    tasks: Arc<ClientUpdateTasks>,
    next: Stage,
}

impl Completion {
    fn finish(mut self, stage: Stage) {
        self.next = stage;
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        self.tasks.lock().stage = std::mem::take(&mut self.next);
    }
}

fn busy() -> SelfUpdateError {
    SelfUpdateError::Install("客户端更新正在进行，请稍后再试".into())
}

fn offer(id: u32, update: &PendingClientUpdate) -> ClientUpdateOffer {
    ClientUpdateOffer {
        id,
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        notes: update.notes.clone(),
    }
}

impl ClientUpdateFacade {
    pub fn releases_url(&self) -> String {
        self_update::fallback_releases_url_for_channel(self.channel)
    }

    pub async fn check(&self) -> Result<ClientUpdateCheck, SelfUpdateError> {
        self.check_with(check_for_update_for_channel(self.channel))
            .await
    }

    async fn check_with(
        &self,
        request: impl std::future::Future<Output = Result<Option<PendingClientUpdate>, SelfUpdateError>>,
    ) -> Result<ClientUpdateCheck, SelfUpdateError> {
        let mut completion = {
            let mut s = self.tasks.lock();
            match &s.stage {
                Stage::Checking
                | Stage::Downloading(..)
                | Stage::Installing
                | Stage::RestartRequested(_)
                | Stage::Restarting => {
                    return Err(busy());
                }
                Stage::Ready(version) => {
                    return Ok(ClientUpdateCheck::Ready {
                        version: version.clone(),
                    })
                }
                _ => {}
            }
            s.stage = Stage::Checking;
            Completion {
                tasks: Arc::clone(&self.tasks),
                next: Stage::Idle,
            }
        };
        let Some(update) = self.state.scope(Box::pin(request)).await? else {
            return Ok(ClientUpdateCheck::Latest {
                current_version: current_app_version(),
            });
        };
        let id = {
            let mut s = self.tasks.lock();
            s.sequence = s.sequence.checked_add(1).ok_or_else(busy)?;
            s.sequence
        };
        let result = ClientUpdateCheck::Available(offer(id, &update));
        completion.next = Stage::Available(id, Arc::new(update));
        Ok(result)
    }

    pub fn cancel(&self, offer_id: u32) -> bool {
        if let Stage::Downloading(id, tx) = &self.tasks.lock().stage {
            if *id == offer_id {
                tx.send_replace(true);
                return true;
            }
        }
        false
    }

    pub async fn download_and_install<F>(
        &self,
        offer_id: u32,
        progress: F,
    ) -> Result<InstallOutcome, SelfUpdateError>
    where
        F: FnMut(ClientUpdateProgress) + Send,
    {
        self.download_and_install_with(offer_id, progress, None)
            .await
    }

    async fn download_and_install_with<F>(
        &self,
        offer_id: u32,
        progress: F,
        fixture_pubkey: Option<&str>,
    ) -> Result<InstallOutcome, SelfUpdateError>
    where
        F: FnMut(ClientUpdateProgress) + Send,
    {
        let (update, rx, completion) = {
            let mut s = self.tasks.lock();
            let Stage::Available(id, update) = &s.stage else {
                return Err(busy());
            };
            if *id != offer_id {
                return Err(SelfUpdateError::Install(
                    "更新结果已过期，请重新检查".into(),
                ));
            }
            let update = update.clone();
            let (tx, rx) = watch::channel(false);
            s.stage = Stage::Downloading(offer_id, tx);
            (
                update.clone(),
                rx,
                Completion {
                    tasks: Arc::clone(&self.tasks),
                    next: Stage::Available(offer_id, update),
                },
            )
        };

        let verified = self
            .state
            .scope(Box::pin(async {
                if let Some(pubkey) = fixture_pubkey {
                    self_update::download_and_verify_with_pubkey(
                        &update,
                        &self.data_dir,
                        pubkey,
                        Some(rx.clone()),
                        progress,
                    )
                    .await
                } else {
                    download_release_artifact(
                        &update,
                        self.channel,
                        &self.data_dir,
                        Some(rx.clone()),
                        progress,
                    )
                    .await
                }
            }))
            .await?;

        // Cancellation and irreversible platform installation claim the
        // same stage under a lock. A successful cancel cannot launch an installer.
        let cancelled = {
            let mut s = self.tasks.lock();
            let cancelled = *rx.borrow();
            if !cancelled {
                s.stage = Stage::Installing;
            }
            cancelled
        };
        if cancelled {
            let _ = tokio::fs::remove_file(verified).await;
            return Err(SelfUpdateError::Cancelled);
        }

        let state = Arc::clone(&self.state);
        self.tokio
            .spawn_blocking(move || {
                let download_dir = if TargetPlatform::detect()? == TargetPlatform::LinuxX8664Deb {
                    crate::services::settings::get_settings(&state)
                        .map_err(|err| SelfUpdateError::Install(err.to_string()))?
                        .get("download_dir")
                        .map(|dir| dir.trim())
                        .filter(|dir| !dir.is_empty())
                        .map(crate::installer::expand_env_path)
                } else {
                    None
                };
                let result = install_verified_update(&verified, download_dir.as_deref())?;
                completion.finish(if result == InstallOutcome::ReadyToRestart {
                    Stage::Ready(update.version.clone())
                } else {
                    Stage::Idle
                });
                Ok(result)
            })
            .await
            .map_err(|error| SelfUpdateError::Install(error.to_string()))?
    }

    /// Relaunch only an update which passed verification and completed handoff.
    /// A failed launch restores Ready, so the user can retry without reinstalling.
    pub async fn restart(&self) -> Result<(), SelfUpdateError> {
        self.restart_with(false, relaunch_current_app).await
    }

    /// GPUI must release its single-instance guard before spawning the next app.
    pub fn request_restart_on_exit(&self) -> Result<(), SelfUpdateError> {
        let mut s = self.tasks.lock();
        if let Stage::Ready(version) = &s.stage {
            s.stage = Stage::RestartRequested(version.clone());
            Ok(())
        } else {
            Err(SelfUpdateError::Install("没有等待重启的客户端更新".into()))
        }
    }

    /// Called only after the UI loop and release of single-instance resources.
    pub fn finish_requested_restart_after_loop(&self) -> Result<(), SelfUpdateError> {
        if !matches!(&self.tasks.lock().stage, Stage::RestartRequested(_)) {
            return Ok(());
        }
        let completion = self.claim_restart(true)?;
        relaunch_current_app()?;
        completion.finish(Stage::Idle);
        Ok(())
    }

    fn claim_restart(&self, after_exit: bool) -> Result<Completion, SelfUpdateError> {
        let mut s = self.tasks.lock();
        let version = match (&s.stage, after_exit) {
            (Stage::Ready(version), false) | (Stage::RestartRequested(version), true) => version,
            _ => return Err(SelfUpdateError::Install("没有等待重启的客户端更新".into())),
        };
        let next = Stage::Ready(version.clone());
        s.stage = Stage::Restarting;
        Ok(Completion {
            tasks: Arc::clone(&self.tasks),
            next,
        })
    }

    async fn restart_with(
        &self,
        after_exit: bool,
        launch: impl FnOnce() -> Result<(), SelfUpdateError> + Send + 'static,
    ) -> Result<(), SelfUpdateError> {
        let completion = self.claim_restart(after_exit)?;
        self.tokio
            .spawn_blocking(move || {
                launch()?;
                completion.finish(Stage::Idle);
                Ok(())
            })
            .await
            .map_err(|error| SelfUpdateError::Install(error.to_string()))?
    }
}

#[cfg(test)]
mod tests;
