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
        if self.store.root.is_some() { return; }
        let mut entries = self.store.local.lock().unwrap_or_else(|e|e.into_inner());
        for (key, held) in self.keys.get_mut().unwrap_or_else(|e|e.into_inner()) {
            if let Some(entry) = entries.get_mut(key) {
                if held.exclusive {entry.writer = false;} else {entry.readers -= 1;}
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
    pub fn new() -> Self {Self::default()}

    pub fn with_lock_directory(root: PathBuf) -> Self {
        let mut registry = Self::default();
        registry.coordinator.root = Some(root);
        registry
    }

    pub fn try_acquire(&self, id: &str) -> Result<InstallLockGuard, String> {
        let guard = InstallLockGuard(Arc::new(Lease{store:self.coordinator.clone(), keys:Mutex::default()}));
        guard.lock_app(id)?;
        Ok(guard)
    }
}

fn open_lock(root: &Path, key: &str) -> io::Result<File> {
    if !root.is_absolute() {return Err(io::ErrorKind::InvalidInput.into());}
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(root) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    let dir = fs::symlink_metadata(root)?;
    if !dir.is_dir() {return Err(io::ErrorKind::PermissionDenied.into());}
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if dir.mode() & 0o077 != 0 {return Err(io::ErrorKind::PermissionDenied.into());}
    }
    let path = root.join(key);
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.is_file() {return Err(io::ErrorKind::PermissionDenied.into());}
    }
    let file = File::options().read(true).write(true).create(true).truncate(false).open(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        if meta.nlink()!=1 || meta.uid()!=dir.uid() {return Err(io::ErrorKind::PermissionDenied.into());}
    }
    Ok(file)
}

fn digest(raw:&str) -> String { hex::encode(Sha256::digest(raw)) }

impl InstallLockGuard {
    pub async fn scope<F: Future>(&self, f: F) -> F::Output { ACTIVE.scope(self.clone(),f).await }

    fn acquire(&self, requested: BTreeMap<String,bool>) -> Result<(),String> {
        let mut held = self.0.keys.lock().map_err(|_|BUSY)?;
        for (key,exclusive) in requested {
            if let Some(old) = held.get(&key) {
                if exclusive && !old.exclusive {return Err(BUSY.into());}
                continue;
            }
            let file = if let Some(root)=&self.0.store.root {
                let file=open_lock(root,&key).map_err(|e|format!("无法建立资源锁: {e}"))?;
                if exclusive {file.try_lock()} else {file.try_lock_shared()}.map_err(|_|BUSY)?;
                Some(file)
            } else {
                let mut entries=self.0.store.local.lock().map_err(|_|BUSY)?;
                let entry=entries.entry(key.clone()).or_default();
                if entry.writer || (exclusive && entry.readers != 0) {return Err(BUSY.into());}
                if exclusive {entry.writer=true;} else {entry.readers+=1;}
                None
            };
            held.insert(key,Held{exclusive,file});
        }
        Ok(())
    }

    pub fn lock_app(&self,id:&str)->Result<(),String>{
        self.acquire(BTreeMap::from([(digest(&format!("app:{}",yezi_model::canonical_lookup_id(id))),true)]))
    }

    pub fn lock_package(&self,name:&str)->Result<(),String>{
        let package=name.trim().split(':').next().unwrap_or("").to_lowercase();
        self.acquire(BTreeMap::from([(digest(&format!("pkg:{package}")),true)]))
    }

    pub fn lock_registry(&self,key:&str)->Result<(),String>{
        let mut keys=BTreeMap::new();
        let mut path=String::from("reg:");
        let lower=key.to_lowercase().replace("hkey_current_user","hkcu").replace("hkey_local_machine","hklm");
        let mut parts=lower.split('\\').filter(|p|!p.is_empty() && *p!="wow6432node").peekable();
        while let Some(part)=parts.next(){
            path.push('\\');
            path.push_str(part);
            keys.insert(digest(&path),parts.peek().is_none());
        }
        self.acquire(keys)
    }

    pub fn lock_installed(&self,app:&InstalledApp)->Result<(),String>{
        if yezi_scanner::NodePm::from_method(&app.install_method).is_some(){
            self.lock_package(&app.asset_name)?;
        }
        self.lock_path(Path::new(yezi_scanner::version::unquote_path(&app.install_path)))
    }

    pub fn lock_path(&self,path:&Path)->Result<(),String>{
        if path.as_os_str().is_empty() {return Ok(());}
        let absolute=std::path::absolute(path).map_err(|e|e.to_string())?;
        let mut keys=BTreeMap::new();
        for p in absolute.ancestors(){
            let exclusive=p==absolute;
            let name=p.to_string_lossy().to_lowercase();
            keys.entry(digest(&format!("path:{name}"))).or_insert(exclusive);
            match identity(p) {
                Ok(id)=>{keys.entry(digest(&id)).or_insert(exclusive);}
                Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
                Err(e)=> return Err(format!("无法核实资源身份: {e}")),
            }
        }
        self.acquire(keys)
    }

    pub fn revision(&self)->Result<String,String>{
        let held=self.0.keys.lock().map_err(|_|BUSY)?;
        let mut hash=Sha256::new();
        for (key,item) in held.iter(){
            hash.update(key);
            let stamp=if let Some(mut file)=item.file.as_ref(){
                file.rewind().map_err(|e|e.to_string())?;
                let mut stamp=Stamp::default();
                if file.metadata().map_err(|e|e.to_string())?.len()>0 {
                    file.read_exact(&mut stamp).map_err(|e|e.to_string())?;
                }
                stamp
            }else{
                self.0.store.local.lock().map_err(|_|BUSY)?[key].stamp
            };
            hash.update(stamp);
        }
        Ok(hex::encode(hash.finalize()))
    }

    pub fn invalidate(&self)->Result<(),String>{
        let held=self.0.keys.lock().map_err(|_|BUSY)?;
        let mut stamp=Stamp::default();
        getrandom::fill(&mut stamp).map_err(|e|e.to_string())?;
        for (key,item) in held.iter().filter(|(_,v)|v.exclusive) {
            if let Some(mut file)=item.file.as_ref(){
                file.rewind().and_then(|_|file.write_all(&stamp)).and_then(|_|file.sync_all()).map_err(|e|e.to_string())?;
            }else{
                self.0.store.local.lock().map_err(|_|BUSY)?.entry(key.clone()).or_default().stamp=stamp;
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
fn identity(path:&Path)->io::Result<String>{
    use std::os::unix::fs::MetadataExt;
    let meta=fs::metadata(path)?;
    Ok(format!("inode:{}:{}",meta.dev(),meta.ino()))
}

#[cfg(windows)]
fn identity(path:&Path)->io::Result<String>{
    use std::os::windows::{fs::OpenOptionsExt,io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};
    let file=File::options().access_mode(0x80).custom_flags(0x02000000).open(path)?;
    // The file keeps its handle alive throughout this read-only query.
    unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION=std::mem::zeroed();
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info)==0 {return Err(io::Error::last_os_error());}
        Ok(format!("file:{}:{}:{}",info.dwVolumeSerialNumber,info.nFileIndexHigh,info.nFileIndexLow))
    }
}
