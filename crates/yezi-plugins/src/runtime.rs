use super::*;
use crate::{
    host::Host,
    package::{archive, read},
};
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::{watch, Mutex as AsyncMutex};
use yezi_net::client_registry::{configured, PoolKind};

type Prepared = Option<Result<Host>>;
type Flight = watch::Receiver<Prepared>;
pub struct Runtime {
    dir: PathBuf,
    build: Option<Build>,
    policy: Arc<Policy>,
    info: Mutex<RuntimeInfo>,
    host: Mutex<Option<Host>>,
    flight: Mutex<Option<std::sync::Weak<watch::Sender<Prepared>>>>,
    operation: AsyncMutex<()>,
    failures: Arc<AtomicU64>,
    notify: Arc<dyn Fn() + Send + Sync>,
    #[cfg(test)]
    pub fixture: Mutex<Option<std::result::Result<PathBuf, Error>>>,
}
fn executable(dir: &Path, b: &Build) -> PathBuf {
    dir.join(&b.version).join("bun.exe")
}
fn verify(path: &Path, b: &Build) -> bool {
    read(path, b.size).is_ok_and(|v| v.len() == b.size && digest(&v) == b.binary)
}
fn unpack(data: Vec<u8>, b: &Build) -> Result<Vec<u8>> {
    if data.len() != b.bytes || digest(&data) != b.sha256 {
        return Err(Error::Integrity);
    }
    let mut zip = archive(&data, 2)?;
    if zip
        .file_names()
        .any(|s| s != b.entry && s != b.entry.trim_end_matches("bun.exe"))
    {
        return Err(Error::Integrity);
    }
    let mut out = Vec::new();
    let file = zip.by_name(&b.entry)?;
    if file.is_symlink() || file.size() != b.size as u64 {
        return Err(Error::Integrity);
    }
    file.take(b.size as u64 + 1).read_to_end(&mut out)?;
    if out.len() != b.size || digest(&out) != b.binary {
        return Err(Error::Integrity);
    }
    Ok(out)
}
impl Runtime {
    pub fn new(dir: PathBuf, policy: Arc<Policy>, notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        let target = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let build = policy.targets.get(&target).cloned();
        let mut info = RuntimeInfo {
            target,
            state: RuntimeState::Unsupported,
            ..Default::default()
        };
        if let Some(b) = &build {
            info.bytes = b.bytes;
            info.version = b.version.clone();
            let path = executable(&dir, b);
            info.disk = path.metadata().map_or(0, |m| m.len() as usize);
            info.state = if info.disk > 0 && path.with_extension("verified").is_file() {
                RuntimeState::Ready
            } else {
                RuntimeState::Missing
            };
        }
        Self {
            dir,
            build,
            policy,
            notify,
            operation: AsyncMutex::new(()),
            failures: Arc::default(),
            info: Mutex::new(info),
            host: Mutex::new(None),
            flight: Mutex::new(None),
            #[cfg(test)]
            fixture: Mutex::new(Some(Err(Error::Download))),
        }
    }
    pub fn epoch(&self) -> u64 {
        self.failures.load(Ordering::Acquire)
    }
    pub fn snapshot(&self) -> RuntimeInfo {
        let mut info = self.info.lock().unwrap().clone();
        info.pid = self.current().map(|h| h.pid);
        info
    }
    pub fn current(&self) -> Option<Host> {
        self.host
            .lock()
            .unwrap()
            .as_ref()
            .filter(|h| h.alive())
            .cloned()
    }
    fn update(&self, f: impl FnOnce(&mut RuntimeInfo)) {
        f(&mut self.info.lock().unwrap());
        (self.notify)();
    }
    async fn download(&self, b: &Build, stop: &CancellationToken) -> Result<Vec<u8>> {
        #[cfg(test)]
        let fixture = self.fixture.lock().unwrap().clone();
        #[cfg(test)]
        if let Some(path) = fixture {
            tokio::time::sleep(Duration::from_millis(100)).await;
            return read(&path?, b.bytes);
        }
        let client = configured(PoolKind::Download, &[]).map_err(|_| Error::Download)?;
        let mut resp = tokio::select! {
        _=stop.cancelled()=>return Err(Error::Cancelled),
        resp=client.get(&b.url).timeout(Duration::from_secs(self.policy.download_seconds)).send()=>resp.map_err(|_|Error::Download)?
        };
        if !resp.status().is_success()
            || resp.url().scheme() != "https"
            || resp.content_length().is_some_and(|n| n != b.bytes as u64)
        {
            return Err(Error::Download);
        }
        let mut out = Vec::new();
        let mut mark = 0;
        loop {
            let next = tokio::select! {
            _=stop.cancelled()=>return Err(Error::Cancelled),
            chunk=resp.chunk()=>chunk.map_err(|_|Error::Download)?
            };
            let Some(chunk) = next else { break };
            if out.len() + chunk.len() > b.bytes {
                return Err(Error::Limit);
            }
            out.extend_from_slice(&chunk);
            if out.len() - mark >= b.bytes / 100 || out.len() == b.bytes {
                mark = out.len();
                self.update(|i| i.downloaded = mark);
            }
        }
        Ok(out)
    }
    async fn prepare(&self, repair: bool, stop: &CancellationToken, epoch: u64) -> Result<Host> {
        let b = self.build.as_ref().ok_or(Error::Unsupported)?;
        if !repair {
            let host = self.current();
            if epoch != self.epoch() {
                return Err(Error::Host);
            }
            if let Some(h) = host {
                return Ok(h);
            }
        }
        let expected_ready = self.snapshot().state == RuntimeState::Ready;
        self.update(|i| {
            i.state = RuntimeState::Preparing;
            i.downloaded = 0;
            i.error = None;
        });
        let path = executable(&self.dir, b);
        let valid = tokio::task::spawn_blocking({
            let path = path.clone();
            let b = b.clone();
            move || verify(&path, &b)
        })
        .await
        .map_err(|_| Error::Io)?;
        if stop.is_cancelled() {
            return Err(Error::Cancelled);
        }
        // The confirmation for a ready runtime did not announce a download.
        if !valid && !repair && expected_ready {
            return Err(Error::Integrity);
        }
        if repair || !valid {
            let data = self.download(b, stop).await?;
            let binary = tokio::task::spawn_blocking({
                let b = b.clone();
                move || unpack(data, &b)
            })
            .await
            .map_err(|_| Error::Io)??;
            let parent = path.parent().ok_or(Error::Io)?;
            fs::create_dir_all(parent)?;
            let staging = tempfile::tempdir_in(parent)?;
            let exe = staging.path().join("bun.exe");
            fs::write(&exe, binary)?;
            if !verify(&exe, b) {
                return Err(Error::Integrity);
            }
            if stop.is_cancelled() {
                return Err(Error::Cancelled);
            }
            self.close_host().await;
            let probe = Host::start(&exe, self.policy.clone(), b, Arc::default()).await?;
            probe.shutdown().await;
            if stop.is_cancelled() {
                return Err(Error::Cancelled);
            }
            fs::rename(&exe, &path)?;
        } else {
            self.close_host().await;
        }
        if stop.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if !repair && epoch != self.epoch() {
            return Err(Error::Host);
        }
        let host = Host::start(&path, self.policy.clone(), b, self.failures.clone()).await?;
        if stop.is_cancelled() {
            host.shutdown().await;
            return Err(Error::Cancelled);
        }
        *self.host.lock().unwrap() = Some(host.clone());
        let _ = atomic(&path.with_extension("verified"), b.binary.as_bytes());
        self.update(|i| {
            i.state = RuntimeState::Ready;
            i.disk = b.size;
            i.downloaded = b.bytes;
            i.error = None
        });
        Ok(host)
    }
    fn subscribe(self: &Arc<Self>, repair: bool, epoch: u64) -> Flight {
        let mut slot = self.flight.lock().unwrap();
        if let Some(tx) = slot.as_ref().and_then(std::sync::Weak::upgrade) {
            if tx.receiver_count() > 0 {
                return tx.subscribe();
            }
        }
        let (tx, rx) = watch::channel(None);
        let tx = Arc::new(tx);
        *slot = Some(Arc::downgrade(&tx));
        let this = self.clone();
        let signals = yezi_net::RuntimeSignals::scoped();
        let prepare = async move {
            let _lock = this.operation.lock().await;
            let stop = CancellationToken::new();
            let work = this.prepare(repair, &stop, epoch);
            tokio::pin!(work);
            let result = tokio::select! {
            v=&mut work=>v,
            _=tx.closed()=>{stop.cancel();work.await}
            };
            if let Err(e) = result {
                this.update(|i| {
                    i.state = match e {
                        Error::Unsupported => RuntimeState::Unsupported,
                        Error::Cancelled if i.disk == 0 => RuntimeState::Missing,
                        _ => RuntimeState::Failed,
                    };
                    i.error = Some(e);
                });
            }
            let _ = tx.send(Some(result));
        };
        tokio::spawn(async move {
            match signals {
                Some(s) => s.scope(prepare).await,
                None => prepare.await,
            }
        });
        rx
    }
    pub async fn acquire(
        self: &Arc<Self>,
        repair: bool,
        cancel: &CancellationToken,
    ) -> Result<Host> {
        self.acquire_at(repair, cancel, self.epoch()).await
    }
    pub async fn acquire_at(
        self: &Arc<Self>,
        repair: bool,
        cancel: &CancellationToken,
        epoch: u64,
    ) -> Result<Host> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if !repair {
            let host = self.current();
            if epoch != self.epoch() {
                return Err(Error::Host);
            }
            if let Some(h) = host {
                return Ok(h);
            }
        }
        let mut rx = self.subscribe(repair, epoch);
        let result = tokio::select! {
        biased;
        _=cancel.cancelled()=>Err(Error::Cancelled),
        result=rx.wait_for(|r|r.is_some())=>result.map_err(|_|Error::Host)?.clone().ok_or(Error::Host)?
        };
        if !repair && epoch != self.epoch() {
            return Err(Error::Host);
        }
        result
    }
    async fn close_host(&self) {
        let old = self.host.lock().unwrap().take();
        if let Some(h) = old {
            h.shutdown().await;
        }
    }
    pub async fn close(&self, clean: bool) -> Result<()> {
        let _lock = self.operation.lock().await;
        self.close_host().await;
        if clean && self.dir.try_exists()? {
            fs::remove_dir_all(&self.dir)?;
            self.update(|i| {
                i.state = RuntimeState::Missing;
                i.disk = 0;
                i.downloaded = 0;
                i.error = None
            });
        }
        Ok(())
    }
}
