//! Cooperating engines lock a leaf exclusively and take shared locks on its
//! ancestors. Lock names contain neither user paths nor channel-specific data.
use super::InstallLockRegistry;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::future::Future;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use yezi_model::models::InstalledApp;

const BUSY: &str = "应用或相关资源正在使用，请稍后再试";
type Stamp = [u8; 16];

#[derive(Default)]
struct Entry {
    readers: usize,
    writer: bool,
    stamp: Stamp,
}

#[derive(Default, Clone)]
pub(super) struct Coordinator {
    root: Option<PathBuf>,
    // Isolated hosts need the same lock compatibility rules without touching
    // the current user's profile.
    local: Arc<Mutex<BTreeMap<String, Entry>>>,
}

struct Held {
    exclusive: bool,
    file: Option<File>,
}

struct Lease {
    store: Coordinator,
    keys: Mutex<BTreeMap<String, Held>>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.store.root.is_some() {
            // Close-on-exec covers the child after exec, but an unrelated freshly
            // forked child can briefly hold a duplicate open-file description.
            // The last owning Lease, not such a duplicate, ends the operation.
            #[cfg(unix)]
            for held in self
                .keys
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .values()
            {
                if let Some(file) = held.file.as_ref() {
                    let _ = file.unlock();
                }
            }
            return;
        }
        let mut entries = self.store.local.lock().unwrap_or_else(|e| e.into_inner());
        for (key, held) in self.keys.get_mut().unwrap_or_else(|e| e.into_inner()) {
            if let Some(entry) = entries.get_mut(key) {
                if held.exclusive {
                    entry.writer = false;
                } else {
                    entry.readers -= 1;
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct InstallLockGuard(Arc<Lease>);

tokio::task_local! {static ACTIVE: InstallLockGuard;}

pub fn current_guard() -> Option<InstallLockGuard> {
    ACTIVE.try_with(Clone::clone).ok()
}

impl InstallLockRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_lock_directory(root: PathBuf) -> Self {
        let mut registry = Self::default();
        registry.coordinator.root = Some(root);
        registry
    }

    pub fn try_acquire(&self, id: &str) -> Result<InstallLockGuard, String> {
        self.coordinator.try_acquire(id)
    }
}

impl Coordinator {
    pub(super) fn try_acquire(&self, id: &str) -> Result<InstallLockGuard, String> {
        let guard = InstallLockGuard(Arc::new(Lease {
            store: self.clone(),
            keys: Mutex::default(),
        }));
        guard.lock_app(id)?;
        Ok(guard)
    }
}

pub fn default_lock_directory() -> PathBuf {
    std::env::home_dir()
        .unwrap_or_default()
        .join(".yezi-operation-locks")
}

pub(crate) fn open_lock(root: &Path, key: &str) -> io::Result<File> {
    if !root.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match super::protected::create_installer_dir(root) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let dir = fs::symlink_metadata(root)?;
    if !dir.is_dir() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if dir.mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let path = root.join(key);
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.is_file() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        if meta.nlink() != 1 || meta.uid() != dir.uid() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(file)
}

fn digest(raw: &str) -> String {
    hex::encode(Sha256::digest(raw))
}

impl InstallLockGuard {
    pub async fn scope<F: Future>(&self, f: F) -> F::Output {
        ACTIVE.scope(self.clone(), f).await
    }

    fn acquire(&self, requested: BTreeMap<String, bool>) -> Result<(), String> {
        let mut held = self.0.keys.lock().map_err(|_| BUSY)?;
        for (key, exclusive) in requested {
            if let Some(old) = held.get(&key) {
                if exclusive && !old.exclusive {
                    return Err(BUSY.into());
                }
                continue;
            }
            let file = if let Some(root) = &self.0.store.root {
                let file = open_lock(root, &key).map_err(|e| format!("无法建立资源锁: {e}"))?;
                if exclusive {
                    file.try_lock()
                } else {
                    file.try_lock_shared()
                }
                .map_err(|_| BUSY)?;
                Some(file)
            } else {
                let mut entries = self.0.store.local.lock().map_err(|_| BUSY)?;
                let entry = entries.entry(key.clone()).or_default();
                if entry.writer || (exclusive && entry.readers != 0) {
                    return Err(BUSY.into());
                }
                if exclusive {
                    entry.writer = true;
                } else {
                    entry.readers += 1;
                }
                None
            };
            held.insert(key, Held { exclusive, file });
        }
        Ok(())
    }

    pub fn lock_app(&self, id: &str) -> Result<(), String> {
        self.acquire(BTreeMap::from([(
            digest(&format!("app:{}", yezi_model::canonical_lookup_id(id))),
            true,
        )]))
    }

    pub fn lock_package(&self, name: &str) -> Result<(), String> {
        let package = name.trim().split(':').next().unwrap_or("").to_lowercase();
        self.acquire(BTreeMap::from([(digest(&format!("pkg:{package}")), true)]))
    }

    pub fn lock_registry(&self, key: &str) -> Result<(), String> {
        let mut keys = BTreeMap::new();
        let mut path = String::from("reg:");
        let lower = key
            .to_lowercase()
            .replace("hkey_current_user", "hkcu")
            .replace("hkey_local_machine", "hklm");
        let mut parts = lower
            .split('\\')
            .filter(|p| !p.is_empty() && *p != "wow6432node")
            .peekable();
        while let Some(part) = parts.next() {
            path.push('\\');
            path.push_str(part);
            keys.insert(digest(&path), parts.peek().is_none());
        }
        self.acquire(keys)
    }

    pub fn lock_installed(&self, app: &InstalledApp) -> Result<(), String> {
        if yezi_scanner::NodePm::from_method(&app.install_method).is_some() {
            self.lock_package(&app.asset_name)?;
        }
        self.lock_path(Path::new(yezi_scanner::version::unquote_path(
            &app.install_path,
        )))
    }

    pub fn lock_path(&self, path: &Path) -> Result<(), String> {
        if path.as_os_str().is_empty() {
            return Ok(());
        }
        let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
        let mut keys = BTreeMap::new();
        for p in absolute.ancestors() {
            let exclusive = p == absolute;
            let name = p.to_string_lossy().to_lowercase();
            keys.entry(digest(&format!("path:{name}")))
                .or_insert(exclusive);
            match identity(p) {
                Ok(id) => {
                    keys.entry(digest(&id)).or_insert(exclusive);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(format!("无法核实资源身份: {e}")),
            }
        }
        self.acquire(keys)
    }

    pub fn revision(&self) -> Result<String, String> {
        self.revision_of(None)
    }

    #[cfg(any(windows, test))]
    pub(crate) fn app_revision(&self, id: &str) -> Result<String, String> {
        self.revision_of(Some(&digest(&format!(
            "app:{}",
            yezi_model::canonical_lookup_id(id)
        ))))
    }

    fn revision_of(&self, only: Option<&str>) -> Result<String, String> {
        let held = self.0.keys.lock().map_err(|_| BUSY)?;
        if only.is_some_and(|id| !held.contains_key(id)) {
            return Err("应用未加锁".into());
        }
        let mut hash = Sha256::new();
        for (key, item) in held.iter() {
            if only.is_some_and(|id| id != key) {
                continue;
            }
            hash.update(key);
            let stamp = if let Some(mut file) = item.file.as_ref() {
                file.rewind().map_err(|e| e.to_string())?;
                let mut stamp = Stamp::default();
                if file.metadata().map_err(|e| e.to_string())?.len() > 0 {
                    file.read_exact(&mut stamp).map_err(|e| e.to_string())?;
                }
                stamp
            } else {
                self.0.store.local.lock().map_err(|_| BUSY)?[key].stamp
            };
            hash.update(stamp);
        }
        Ok(hex::encode(hash.finalize()))
    }

    pub fn invalidate(&self) -> Result<(), String> {
        let held = self.0.keys.lock().map_err(|_| BUSY)?;
        let mut stamp = Stamp::default();
        getrandom::fill(&mut stamp).map_err(|e| e.to_string())?;
        for (key, item) in held.iter().filter(|(_, v)| v.exclusive) {
            if let Some(mut file) = item.file.as_ref() {
                file.rewind()
                    .and_then(|_| file.write_all(&stamp))
                    .and_then(|_| file.sync_all())
                    .map_err(|e| e.to_string())?;
            } else {
                self.0
                    .store
                    .local
                    .lock()
                    .map_err(|_| BUSY)?
                    .entry(key.clone())
                    .or_default()
                    .stamp = stamp;
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
pub(super) fn identity(path: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(path)?;
    Ok(format!("inode:{}:{}", meta.dev(), meta.ino()))
}

#[cfg(windows)]
pub(super) fn identity(path: &Path) -> io::Result<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let file = File::options()
        .access_mode(0x80)
        .custom_flags(0x02000000)
        .open(path)?;
    // The file keeps its handle alive throughout this read-only query.
    unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(format!(
            "file:{}:{}:{}",
            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn normal_lease_completion_releases_its_lock_despite_a_transient_duplicate_descriptor() {
        let tmp = tempfile::tempdir().unwrap();
        let registry = InstallLockRegistry::with_lock_directory(tmp.path().join("locks"));
        let lease = registry.try_acquire("acme/one").unwrap();
        // A concurrently starting process can inherit the same open-file description
        // briefly between fork and exec even though the descriptor is close-on-exec.
        let _copy = lease
            .0
            .keys
            .lock()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .file
            .as_ref()
            .unwrap()
            .try_clone()
            .unwrap();
        assert!(registry.try_acquire("acme/one").is_err());
        drop(lease);
        let _next = registry.try_acquire("acme/one").unwrap();
    }

    #[tokio::test]
    async fn cancelling_waiter_does_not_release_busy_worker() {
        let registry = InstallLockRegistry::new();
        let lock = registry.try_acquire("Org/App").unwrap();
        let (started, started_rx) = tokio::sync::oneshot::channel();
        let (finish, finish_rx) = std::sync::mpsc::channel();
        let waiter = tokio::spawn(async move {
            lock.scope(crate::installer::run_blocking(move || {
                started.send(()).unwrap();
                finish_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
            }))
            .await
        });
        started_rx.await.unwrap();
        waiter.abort();
        assert!(waiter.await.unwrap_err().is_cancelled());
        assert!(registry.try_acquire("org/app").is_err());
        finish.send(()).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while registry.try_acquire("org/app").is_err() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[test]
    fn two_processes_coordinate_paths_and_resource_stamps() {
        const ROOT: &str = "YEZI_047_LOCK_TEST_FIXTURE";
        if let Some(dir) = std::env::var_os(ROOT) {
            let root = PathBuf::from(dir);
            let locks = InstallLockRegistry::with_lock_directory(root.join("locks"));
            assert!(locks.try_acquire("org/tool").is_err());
            let other = locks.try_acquire("org/another").unwrap();
            other.lock_path(&root.join("tools/sibling")).unwrap();
            assert!(other.lock_path(&root.join("alias")).is_err());
            assert!(other.lock_path(&root.join("TOOLS/ENTRY")).is_err());
            let parent = locks.try_acquire("org/parent").unwrap();
            assert!(parent.lock_path(&root.join("tools")).is_err());
            assert!(parent
                .lock_registry(r"HKEY_CURRENT_USER\Software\Vendor")
                .is_err());
            assert!(parent.lock_package("pkg").is_err());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("tools")).unwrap();
        let path = root.join("tools/entry");
        fs::write(&path, b"fixture").unwrap();
        fs::hard_link(&path, root.join("alias")).unwrap();
        let locks = InstallLockRegistry::with_lock_directory(root.join("locks"));
        let guard = locks.try_acquire("Org/Tool").unwrap();
        let stamp = guard.app_revision("org/tool").unwrap();
        guard.lock_path(&path).unwrap();
        guard.lock_registry(r"HKCU\SOFTWARE\Vendor\App").unwrap();
        guard.lock_package("pkg:amd64").unwrap();
        assert_eq!(stamp, guard.app_revision("org/tool").unwrap());
        let child=std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact","installer::coordination::tests::two_processes_coordinate_paths_and_resource_stamps"])
            .env(ROOT,root).output().unwrap();
        assert!(child.status.success(), "{:?}", child);
        assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
        guard.invalidate().unwrap();
        let after = guard.app_revision("org/tool").unwrap();
        assert_ne!(stamp, after);
        drop(guard);
        let next = InstallLockRegistry::with_lock_directory(root.join("locks"));
        assert_eq!(
            after,
            next.try_acquire("org/tool")
                .unwrap()
                .app_revision("org/tool")
                .unwrap()
        );
    }
}
