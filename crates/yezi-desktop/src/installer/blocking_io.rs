//! The small capability set needed by blocking installation proofs. Moving
//! these owned handles onto a worker must not move a borrow of an IPC host.
use super::{engine::InstallLockGuard, InstallerHost};
use crate::AppResult;
#[cfg(any(target_os = "macos", test))]
use std::path::PathBuf;
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};
use yezi_db::Database;

pub(super) type PackageProbe = fn(&str) -> Option<Option<super::AssetKind>>;

pub(super) trait FileAccess {
    fn file_db(&self) -> Result<MutexGuard<'_, Database>, String>;
    fn file_package_probe(&self) -> PackageProbe;
    #[cfg(all(test, unix))]
    fn file_bundle_root(&self) -> Option<&Path>;

    fn file_supports_bundles(&self) -> bool {
        #[cfg(all(test, unix))]
        if self.file_bundle_root().is_some() {
            return true;
        }
        cfg!(target_os = "macos")
    }
}
impl<H: InstallerHost + ?Sized> FileAccess for H {
    fn file_db(&self) -> Result<MutexGuard<'_, Database>, String> {
        self.db()
    }
    fn file_package_probe(&self) -> PackageProbe {
        self.package_probe()
    }
    #[cfg(all(test, unix))]
    fn file_bundle_root(&self) -> Option<&Path> {
        self.bundle_test_root()
    }
}

pub(super) struct FileContext {
    db: Arc<Mutex<Database>>,
    package_probe: PackageProbe,
    #[cfg(all(test, unix))]
    bundle_root: Option<PathBuf>,
}
impl FileContext {
    pub fn capture(state: &dyn InstallerHost) -> AppResult<Self> {
        Ok(Self {
            db: state.history_db().ok_or("缺少持久存储")?,
            package_probe: state.package_probe(),
            #[cfg(all(test, unix))]
            bundle_root: state.bundle_test_root().map(Path::to_owned),
        })
    }
}
impl FileAccess for FileContext {
    fn file_db(&self) -> Result<MutexGuard<'_, Database>, String> {
        self.db.lock().map_err(|e| e.to_string())
    }
    fn file_package_probe(&self) -> PackageProbe {
        self.package_probe
    }
    #[cfg(all(test, unix))]
    fn file_bundle_root(&self) -> Option<&Path> {
        self.bundle_root.as_deref()
    }
}

pub(super) async fn acquire(state: &dyn InstallerHost, id: &str) -> AppResult<InstallLockGuard> {
    let coordinator = state.install_locks().coordinator.clone();
    let id = id.to_owned();
    Ok(super::run_blocking(move || coordinator.try_acquire(&id)).await??)
}

pub(super) async fn lock_owned(
    state: &dyn InstallerHost,
    app: &str,
    path: &Path,
    guard: InstallLockGuard,
) -> AppResult<()> {
    let access = FileContext::capture(state)?;
    let app = app.to_owned();
    let path = path.to_owned();
    super::run_blocking(move || {
        guard.lock_path(&path)?;
        super::protected::owned(&access, &app, &path)
    })
    .await?
}

/// Keep the source alive when a cancelled caller has a detached blocking job.
#[derive(Clone)]
pub(super) struct StagedDirectory {
    lease: Arc<StageDir>,
}
struct StageDir(Option<tempfile::TempDir>);

impl Drop for StageDir {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn_blocking(move || drop(dir));
            } else {
                drop(dir);
            }
        }
    }
}

tokio::task_local! { static ACTIVE_STAGES: Vec<StagedDirectory>; }

impl StagedDirectory {
    pub async fn create() -> AppResult<Self> {
        Self::create_with(super::protected::download_stage).await
    }

    #[cfg(any(target_os = "macos", test))]
    pub async fn in_dir(dir: PathBuf, prefix: &'static str) -> AppResult<Self> {
        Self::create_with(move || {
            super::protected::private_builder()
                .prefix(prefix)
                .tempdir_in(dir)
        })
        .await
    }

    async fn create_with(
        create: impl FnOnce() -> std::io::Result<tempfile::TempDir> + Send + 'static,
    ) -> AppResult<Self> {
        let dir = super::run_blocking(create).await??;
        Ok(Self {
            lease: Arc::new(StageDir(Some(dir))),
        })
    }
    pub fn path(&self) -> &Path {
        self.lease.0.as_ref().expect("active stage").path()
    }
    pub async fn scope<F: std::future::Future>(&self, f: F) -> F::Output {
        let mut active = current_stages();
        active.push(self.clone());
        ACTIVE_STAGES.scope(active, f).await
    }
    pub async fn close(self) {
        // A detached worker still owns it; let the last holder clean it up.
        if let Ok(mut stage) = Arc::try_unwrap(self.lease) {
            if let Some(dir) = stage.0.take() {
                let _ = super::run_blocking(move || dir.close()).await;
            }
        }
    }
}

pub(super) fn current_stages() -> Vec<StagedDirectory> {
    ACTIVE_STAGES.try_with(Clone::clone).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn cancelled_waiter_cannot_release_the_worker_lease_or_stage() {
        let stage = StagedDirectory::create().await.unwrap();
        let path = stage.path().join("payload");
        tokio::fs::write(&path, b"owned by in-flight worker")
            .await
            .unwrap();
        let unpacked = StagedDirectory::create().await.unwrap();
        let copy = unpacked.path().join("copy");
        tokio::fs::write(&copy, b"nested stage").await.unwrap();
        let registry = super::super::InstallLockRegistry::new();
        let guard = registry.try_acquire("fixture/cancel").unwrap();
        let (started, entering) = tokio::sync::oneshot::channel();
        let (release, done) = std::sync::mpsc::channel();
        let worker_path = path.clone();
        let worker_copy = copy.clone();
        let task = tokio::spawn(async move {
            guard
                .scope(
                    stage.scope(unpacked.scope(super::super::run_blocking(move || {
                        started.send(()).unwrap();
                        done.recv_timeout(std::time::Duration::from_secs(10))
                            .unwrap();
                        assert_eq!(
                            std::fs::read(worker_path).unwrap(),
                            b"owned by in-flight worker"
                        );
                        assert_eq!(std::fs::read(worker_copy).unwrap(), b"nested stage");
                    }))),
                )
                .await
                .unwrap();
        });
        entering.await.unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(registry.try_acquire("fixture/cancel").is_err());
        assert!(tokio::fs::try_exists(&path).await.unwrap());
        assert!(tokio::fs::try_exists(&copy).await.unwrap());
        release.send(()).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                // On Windows, `try_exists` can transiently return `PermissionDenied`
                // while the worker thread is actively deleting the staged directory.
                if matches!(tokio::fs::try_exists(&path).await, Ok(false))
                    && matches!(tokio::fs::try_exists(&copy).await, Ok(false))
                    && registry.try_acquire("fixture/cancel").is_ok()
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }
}
