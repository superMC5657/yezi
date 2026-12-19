use super::downloader_progress::{
    persist_to_open_file, sha256_of_file_cancellable, should_skip_download, verify_terminal_state,
    wait_cancelled, DownloadTraceMeta, PersistError, SkipDone,
};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use yezi_model::models::{DownloadProgressPayload, DownloadTask};
use yezi_net::events::DownloadProgressEventExt;
use yezi_net::log_support::{file_base, http_err_reason, short_reason};

/// 主动取消下载的机器可读错误前缀（前后端统一识别，不触发镜像回退或错误弹窗）。
pub const DOWNLOAD_CANCELLED_MARKER: &str = "download-cancelled:";

const MAX_TERMINAL_SNAPSHOTS: usize = 128;

tokio::task_local! {
    static ATTEMPT_ID: Option<u64>;
}

/// Correlate progress and cancellation with this command, including mirror retries.
/// Legacy callers without an ID keep the original wire format.
pub async fn with_download_attempt<F: std::future::Future>(
    id: Option<u64>,
    command: F,
) -> F::Output {
    ATTEMPT_ID.scope(id, command).await
}

pub(super) fn attempt_id() -> Option<u64> {
    ATTEMPT_ID.try_with(|value| *value).ok().flatten()
}

#[derive(Default)]
struct DownloadRegistryInner {
    seq: u64,
    tasks: HashMap<String, (u64, tokio::sync::watch::Sender<bool>)>,
    snapshots: HashMap<String, DownloadTask>,
    // A UI can send the correlated cancel IPC before the command starts.
    // Keep only a small, short-lived set of exact (app, attempt) pairs.
    early_cancels: HashMap<(String, u64), Instant>,
    recently_closed: VecDeque<(String, u64)>,
}

/// 进程级在途下载任务注册表：按规范小写 `app_id` 索引取消句柄，并经 `seq` 防 ABA 误删；
/// 同时维护进行中与已终结任务快照供 `DownloadRegistry::snapshot` 与滞后重同步使用。
#[derive(Default)]
pub struct DownloadRegistry {
    inner: Mutex<DownloadRegistryInner>,
}

pub struct DownloadGuard<'a> {
    registry: &'a DownloadRegistry,
    key: String,
    seq: u64,
}

impl Drop for DownloadGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.registry.inner.lock() {
            if let Some((cur_seq, _)) = guard.tasks.get(&self.key) {
                if *cur_seq == self.seq {
                    guard.tasks.remove(&self.key);
                    if let Some(id) = guard
                        .snapshots
                        .get(&self.key)
                        .and_then(|task| task.attempt_id)
                    {
                        if guard.recently_closed.len() >= MAX_TERMINAL_SNAPSHOTS {
                            guard.recently_closed.pop_front();
                        }
                        guard.recently_closed.push_back((self.key.clone(), id));
                    }
                    // A selector or an approval gate can exit before transfer.
                    // Never leave its untouched "downloading" placeholder live.
                    if guard.snapshots.get(&self.key).is_some_and(|t| {
                        t.file_name.is_none()
                            && t.state == yezi_model::models::DownloadState::Downloading
                            && t.downloaded_bytes == 0
                    }) {
                        guard.snapshots.remove(&self.key);
                    }
                }
            }
        }
    }
}

impl DownloadRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一次下载任务并获取 RAII 守卫与取消接收端。
    pub fn register(
        &self,
        app_id: &str,
    ) -> (DownloadGuard<'_>, tokio::sync::watch::Receiver<bool>) {
        let key = yezi_net::forge::coord::canonical_lookup_id(app_id);
        let (tx, rx) = tokio::sync::watch::channel(false);
        let seq = {
            let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
            guard.seq = guard.seq.wrapping_add(1);
            let seq = guard.seq;
            if let Some(id) = attempt_id() {
                if guard
                    .early_cancels
                    .remove(&(key.clone(), id))
                    .is_some_and(|when| when.elapsed() < std::time::Duration::from_secs(30))
                {
                    tx.send_replace(true);
                }
            }
            guard.tasks.insert(key.clone(), (seq, tx));
            guard.snapshots.insert(
                key.clone(),
                DownloadTask::from_progress(
                    DownloadProgressPayload {
                        attempt_id: attempt_id(),
                        task_id: key.clone(),
                        downloaded_bytes: 0,
                        total_bytes: 0,
                        speed_bytes_per_sec: 0,
                        state: yezi_model::models::DownloadState::Downloading,
                        message: None,
                        file_name: None,
                    },
                    yezi_model::now_secs(),
                ),
            );
            seq
        };
        (
            DownloadGuard {
                registry: self,
                key,
                seq,
            },
            rx,
        )
    }

    /// 记录一次下载进度或终态变更到快照表（超出上限时仅淘汰最旧的已终结非活跃条目）。
    pub fn record_progress(&self, payload: &DownloadProgressPayload) {
        let key = yezi_net::forge::coord::canonical_lookup_id(&payload.task_id);
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if guard.snapshots.get(&key).is_some_and(|prev| {
            prev.install_reconciled
                || (prev.attempt_id.is_some() && prev.attempt_id != payload.attempt_id)
                || (prev.state == yezi_model::models::DownloadState::Tampered
                    && payload.state != yezi_model::models::DownloadState::Tampered)
        }) {
            return;
        }
        let file_name = payload.file_name.clone().or_else(|| {
            guard
                .snapshots
                .get(&key)
                .and_then(|prev| prev.file_name.clone())
        });
        let mut progress = payload.clone();
        progress.task_id = key.clone();
        progress.file_name = file_name;
        guard.snapshots.insert(
            key,
            DownloadTask::from_progress(progress, yezi_model::now_secs()),
        );
        while guard.snapshots.len() > MAX_TERMINAL_SNAPSHOTS {
            let evict_key = guard
                .snapshots
                .iter()
                .filter(|(k, t)| !guard.tasks.contains_key(*k) && t.is_terminal())
                .min_by_key(|(_, t)| t.updated_at)
                .map(|(k, _)| k.clone());
            let Some(k) = evict_key else {
                break;
            };
            guard.snapshots.remove(&k);
        }
    }

    /// Settle only the original, inactive pending attempt, never a newer transfer.
    pub(super) fn settle_external_check(
        &self,
        app: &str,
        asset: &str,
        attempt: Option<u64>,
        verified: bool,
    ) {
        use yezi_model::models::DownloadState;
        let key = yezi_net::forge::coord::canonical_lookup_id(app);
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if inner.tasks.contains_key(&key) {
            return;
        }
        if let Some(task) = inner.snapshots.get_mut(&key) {
            if task.attempt_id == attempt
                && task.file_name.as_deref() == Some(asset)
                && matches!(
                    task.state,
                    DownloadState::InstallNeedsVerification | DownloadState::RestartRequired
                )
            {
                task.progress.state = if verified {
                    DownloadState::Verified
                } else {
                    DownloadState::CompletedUnverified
                };
                task.install_reconciled = true;
                task.progress.message = None;
                task.updated_at = yezi_model::now_secs();
            }
        }
    }

    /// 返回当前全部下载任务快照（同时包含进行中与已终结任务），按 `task_id` 稳定排序。
    pub fn snapshot(&self) -> Vec<DownloadTask> {
        let guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let mut out: Vec<DownloadTask> = guard.snapshots.values().cloned().collect();
        out.sort_by(|a, b| a.task_id.cmp(&b.task_id));
        out
    }

    /// 向指定 `app_id` 的在途下载发送取消信号；不存在或已结束返回 `false`。
    pub fn cancel(&self, app_id: &str) -> bool {
        self.cancel_attempt(app_id, None)
    }

    /// Send under the same mutex as guard removal: an acknowledged cancellation
    /// is observable before an installer can take ownership of the file.
    pub fn cancel_attempt(&self, app_id: &str, expected: Option<u64>) -> bool {
        let key = yezi_net::forge::coord::canonical_lookup_id(app_id);
        let mut guard = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let observed = guard.snapshots.get(&key).and_then(|t| t.attempt_id);
        if let Some((_, tx)) = guard.tasks.get(&key) {
            return (expected.is_none() || expected == observed) && tx.send(true).is_ok();
        }
        let Some(id) = expected else { return false };
        if observed == Some(id)
            || guard
                .recently_closed
                .iter()
                .any(|closed| closed.0 == key && closed.1 == id)
        {
            return false; // Transfer completed; never cancel the system installer.
        }
        guard
            .early_cancels
            .retain(|_, when| when.elapsed() < std::time::Duration::from_secs(30));
        if guard.early_cancels.len() >= MAX_TERMINAL_SNAPSHOTS {
            return false;
        }
        guard.early_cancels.insert((key, id), Instant::now());
        true
    }
}

/// An armed guard owns only a file that it created exclusively. Normal
/// failures clean up asynchronously; abrupt future cancellation schedules
/// cleanup instead of doing a synchronous unlink on the async worker.
pub(crate) struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    #[cfg(test)]
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn reserve(path: PathBuf) -> std::io::Result<(Self, std::fs::File)> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok((Self(Some(path)), file))
    }

    pub(crate) async fn create_in(dir: &Path) -> std::io::Result<(Self, tokio::fs::File)> {
        let dir = dir.to_owned();
        Self::create_on_worker(move || {
            for _ in 0..4 {
                let id = super::review::random_id().map_err(std::io::Error::other)?;
                let path = dir.join(format!(".yezi-download-{id}.tmp"));
                match Self::reserve(path) {
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                    result => return result,
                }
            }
            Err(std::io::ErrorKind::AlreadyExists.into())
        })
        .await
    }

    pub(crate) async fn create_exact(path: &Path) -> std::io::Result<(Self, tokio::fs::File)> {
        let path = path.to_owned();
        Self::create_on_worker(move || Self::reserve(path)).await
    }

    async fn create_on_worker(
        create: impl FnOnce() -> std::io::Result<(Self, std::fs::File)> + Send + 'static,
    ) -> std::io::Result<(Self, tokio::fs::File)> {
        // Keep guard and file together in the worker result: aborting the
        // waiter during create must not leak a file or delete a collision.
        let (guard, file) = super::run_blocking(create)
            .await
            .map_err(std::io::Error::other)??;
        Ok((guard, tokio::fs::File::from_std(file)))
    }

    pub(crate) fn path(&self) -> &Path {
        self.0.as_deref().expect("armed temporary file guard")
    }

    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }

    pub(crate) async fn cleanup(&mut self) {
        if let Some(path) = &self.0 {
            match remove_temporary(path).await {
                Ok(()) => self.disarm(),
                Err(error) => log::warn!("临时文件清理待核对：{error}"),
            }
        }
    }
}

async fn remove_temporary(path: &Path) -> std::io::Result<()> {
    for retry in 0..=3 {
        match tokio::fs::remove_file(path).await {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error)
                if cfg!(windows) && retry < 3 && super::portable::is_windows_lock_error(&error) =>
            {
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("bounded retries always return on their final attempt")
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            match tokio::runtime::Handle::try_current() {
                Ok(handle) if !std::thread::panicking() => {
                    handle.spawn(async move {
                        let _ = remove_temporary(&path).await;
                    });
                }
                _ => {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

fn resolve_download_client(dl_extra: &[String]) -> Result<reqwest::Client, String> {
    yezi_net::client_registry::configured(yezi_net::client_registry::PoolKind::Download, dl_extra)
}

fn log_download_fail(meta: DownloadTraceMeta<'_>, reason: &str) {
    let mut ev = meta.wide_event("failed", true);
    ev.field("host", meta.dl_host)
        .field("reason", reason)
        .dev_url("url", meta.download_url);
    ev.error();
}

// Only the fixture process trusts its private CA and substitutes DNS. All
// installer session, routing, transfer, cache and hash code remains unchanged.
#[cfg(test)]
pub(super) fn use_local_tls_fixture(host: &str, address: std::net::SocketAddr, ca: &[u8]) {
    let snap = yezi_net::proxy::current_proxy_snapshot();
    let bypass = [host.to_string()];
    let client = yezi_net::client_registry::download_fixture_builder(&snap, &bypass)
        .resolve(host, address)
        .add_root_certificate(reqwest::Certificate::from_pem(ca).unwrap())
        .build()
        .unwrap();
    yezi_net::client_registry::current().install_download_fixture(&snap, &bypass, client);
}

/// 单次安装包下载请求参数包。
pub struct DownloadRequest<'a> {
    pub task_id: &'a str,
    pub download_url: &'a str,
    /// 仅实际生效的镜像 host（见 `mirror::ResolvedDownloadUrl`）；官方直连传空，继承系统代理。
    pub bypass_proxy_hosts: &'a [String],
    pub asset_name: &'a str,
    pub expected_sha256: Option<&'a str>,
    pub custom_download_dir: Option<&'a Path>,
}

/// Only a transfer failure can enter the mirror retry path. Keep the
/// verdict typed until cancellation and fallback have been resolved.
#[derive(Debug)]
pub(crate) enum DownloadFailure {
    Failed(String),
    Cancelled(String),
    Tampered(String),
}

impl DownloadFailure {
    pub(super) fn message(self) -> String {
        match self {
            Self::Failed(msg) | Self::Cancelled(msg) | Self::Tampered(msg) => msg,
        }
    }
}

impl From<String> for DownloadFailure {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

async fn download_with_event_hub(
    hub: Option<&yezi_net::events::EventHub>,
    registry: Option<&DownloadRegistry>,
    req: DownloadRequest<'_>,
    mut cancel_rx: Option<tokio::sync::watch::Receiver<bool>>,
    install_after_download: bool,
) -> Result<(PathBuf, String), DownloadFailure> {
    let task_id = req.task_id;
    let asset_name = req.asset_name;
    download_with_progress_inner(
        req,
        cancel_rx.as_mut(),
        |downloaded, total, speed, status, msg| {
            let (status, msg) = if status == yezi_model::models::DownloadState::Downloading
                && total > 0
                && downloaded >= total
            {
                (yezi_model::models::DownloadState::Verifying, None)
            } else {
                (status, msg)
            };
            let mut payload = DownloadProgressPayload {
                attempt_id: attempt_id(),
                task_id: task_id.to_string(),
                downloaded_bytes: downloaded,
                total_bytes: total,
                speed_bytes_per_sec: speed,
                state: status,
                message: msg,
                file_name: Some(asset_name.to_string()),
            };
            // Preserve the file verdict on the event stream (ADR-0004).
            // The registry must never present that verdict as a completed
            // install while the engine still has to plan, execute and persist.
            if install_after_download && status.is_completed() {
                if let Some(hub) = hub {
                    payload.emit(hub);
                }
                payload.state = yezi_model::models::DownloadState::Installing;
                payload.message = None;
            }
            if let Some(reg) = registry {
                reg.record_progress(&payload);
            }
            if let Some(hub) = hub {
                payload.emit(hub);
            }
        },
    )
    .await
}

/// 下载安装包并经事件总线发送流式进度事件。
pub async fn download_with_progress(
    hub: &yezi_net::events::EventHub,
    req: DownloadRequest<'_>,
) -> Result<(PathBuf, String), String> {
    download_with_event_hub(Some(hub), None, req, None, false)
        .await
        .map_err(DownloadFailure::message)
}

/// 支持协同取消的下载通道（供服务层登记句柄后调用）。
pub async fn download_with_progress_cancellable(
    hub: &yezi_net::events::EventHub,
    req: DownloadRequest<'_>,
    cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<(PathBuf, String), String> {
    download_with_event_hub(Some(hub), None, req, Some(cancel_rx), false)
        .await
        .map_err(DownloadFailure::message)
}

/// 支持协同取消与 [`DownloadRegistry::snapshot`] 同步追踪的下载通道。
pub async fn download_with_progress_tracked(
    hub: &yezi_net::events::EventHub,
    registry: &DownloadRegistry,
    req: DownloadRequest<'_>,
    cancel_rx: tokio::sync::watch::Receiver<bool>,
) -> Result<(PathBuf, String), String> {
    download_with_event_hub(Some(hub), Some(registry), req, Some(cancel_rx), false)
        .await
        .map_err(DownloadFailure::message)
}

/// 支持可选 [`EventHub`] 与 [`DownloadRegistry`] 的下载入口（供 `InstallEngine` 与无事件测试共用）。
pub(crate) async fn download_with_progress_opt(
    hub: Option<&yezi_net::events::EventHub>,
    registry: Option<&DownloadRegistry>,
    req: DownloadRequest<'_>,
    cancel_rx: Option<tokio::sync::watch::Receiver<bool>>,
    install_after_download: bool,
) -> Result<(PathBuf, String), DownloadFailure> {
    download_with_event_hub(hub, registry, req, cancel_rx, install_after_download).await
}

#[cfg(test)]
async fn download_with_progress_core(
    req: DownloadRequest<'_>,
    emit: impl FnMut(u64, u64, u64, yezi_model::models::DownloadState, Option<String>),
) -> Result<(PathBuf, String), String> {
    download_with_progress_inner(req, None, emit)
        .await
        .map_err(DownloadFailure::message)
}

fn cancelled_download_err(
    meta: DownloadTraceMeta<'_>,
    downloaded: u64,
    total_bytes: u64,
    emit: &mut impl FnMut(u64, u64, u64, yezi_model::models::DownloadState, Option<String>),
) -> DownloadFailure {
    let msg = "下载已取消".to_string();
    let mut ev = meta.wide_event("cancelled", true);
    ev.field("host", meta.dl_host)
        .field("bytes", downloaded)
        .dev_url("url", meta.download_url);
    ev.info();
    emit(
        downloaded,
        total_bytes,
        0,
        yezi_model::models::DownloadState::Cancelled,
        Some(msg.clone()),
    );
    DownloadFailure::Cancelled(format!("{DOWNLOAD_CANCELLED_MARKER} {msg}"))
}

async fn download_with_progress_inner(
    req: DownloadRequest<'_>,
    cancel_rx: Option<&mut tokio::sync::watch::Receiver<bool>>,
    emit: impl FnMut(u64, u64, u64, yezi_model::models::DownloadState, Option<String>),
) -> Result<(PathBuf, String), DownloadFailure> {
    let idle = std::time::Duration::from_secs(
        yezi_net::config::get_project_config()
            .network
            .chunk_timeout_seconds,
    );
    download_with_idle_timeout(req, cancel_rx, emit, idle).await
}

async fn download_with_idle_timeout(
    req: DownloadRequest<'_>,
    mut cancel_rx: Option<&mut tokio::sync::watch::Receiver<bool>>,
    mut emit: impl FnMut(u64, u64, u64, yezi_model::models::DownloadState, Option<String>),
    chunk_timeout: std::time::Duration,
) -> Result<(PathBuf, String), DownloadFailure> {
    let DownloadRequest {
        task_id,
        download_url,
        bypass_proxy_hosts,
        asset_name,
        expected_sha256,
        custom_download_dir,
    } = req;
    let client = resolve_download_client(bypass_proxy_hosts)?;

    let started = Instant::now();
    let log_file = file_base(asset_name);
    let dl_trace = yezi_net::z_log::new_trace_id();
    let dl_host = yezi_net::log_support::host_of(download_url);
    let trace_meta = DownloadTraceMeta {
        task_id,
        dl_trace: &dl_trace,
        dl_host: &dl_host,
        log_file: &log_file,
        download_url,
        started,
    };
    let mut start_ev = trace_meta.wide_event("start", false);
    start_ev
        .field("host", &dl_host)
        .dev_url("url", download_url);
    start_ev.info();

    // 解析下载目录与最终落盘路径（流式写入先经唯一 .tmp 文件，完成后再原子 rename）。
    let temp_dir = if let Some(custom) = custom_download_dir {
        custom.to_path_buf()
    } else {
        super::run_blocking(crate::installer::paths::default_download_dir)
            .await
            .map_err(|error| error.to_string())?
    };
    let _ = tokio::fs::create_dir_all(&temp_dir).await;

    let safe_asset_name = Path::new(asset_name)
        .file_name()
        .and_then(|f| f.to_str())
        .unwrap_or("package.bin");
    let safe_task_id: String = task_id
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let file_name = if safe_task_id.is_empty()
        || safe_asset_name
            .to_lowercase()
            .starts_with(&safe_task_id.to_lowercase())
    {
        safe_asset_name.to_string()
    } else {
        format!("{}_{}", safe_task_id, safe_asset_name)
    };
    let final_path = temp_dir.join(file_name);

    // 已下载跳过：只认 SHA256。expected 非空且本地文件存在、大小>0 时对一次哈希，
    // 对上则零网络返回；对不上/无期望哈希一律正常下载覆盖。
    if let Some(expected) = expected_sha256 {
        if !expected.trim().is_empty() {
            let local_len = tokio::fs::metadata(&final_path)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            if local_len > 0 {
                // Checking an existing file says nothing about bytes transferred.
                emit(0, 0, 0, yezi_model::models::DownloadState::Verifying, None);
                let cached =
                    sha256_of_file_cancellable(&final_path, cancel_rx.as_deref().cloned()).await;
                if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
                    return Err(cancelled_download_err(trace_meta, 0, 0, &mut emit));
                }
                if let Ok((_, actual)) = cached {
                    if should_skip_download(local_len, &actual, expected) {
                        return SkipDone {
                            meta: trace_meta,
                            path: final_path,
                            hash: actual,
                            size: local_len,
                            expected: expected_sha256,
                        }
                        .finish_with(&mut emit)
                        .map_err(DownloadFailure::Failed);
                    }
                }
                emit(
                    0,
                    0,
                    0,
                    yezi_model::models::DownloadState::Downloading,
                    None,
                );
            }
        }
    }

    if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
        return Err(cancelled_download_err(trace_meta, 0, 0, &mut emit));
    }

    let resp_result = tokio::select! {
        biased;
        _ = wait_cancelled(cancel_rx.as_deref_mut()) => {
            return Err(cancelled_download_err(trace_meta, 0, 0, &mut emit));
        }
        res = tokio::time::timeout(chunk_timeout, client.get(download_url).send()) => match res {
            Ok(received) => received,
            Err(_) => {
                // Only bound the wait up to the response headers. A slow body gets
                // a fresh idle deadline for each chunk, not this initial deadline.
                yezi_net::proxy::invalidate_proxy_snapshot();
                let reason = format!("等待下载响应头超时（{} 秒）", chunk_timeout.as_secs());
                log_download_fail(trace_meta, &reason);
                emit(0, 0, 0, yezi_model::models::DownloadState::Error, Some(reason.clone()));
                return Err(reason.into());
            }
        },
    };
    if let Err(ref e) = resp_result {
        // 失败即失效快照：紧随其后的用户重试立即感知代理变化。
        yezi_net::proxy::note_transport_error(e);
    }
    let resp = match resp_result {
        Ok(r) => {
            if !r.status().is_success() {
                let err_msg = format!("下载请求失败，HTTP 状态码: {}", r.status());
                log_download_fail(trace_meta, &short_reason(&err_msg));
                emit(
                    0,
                    0,
                    0,
                    yezi_model::models::DownloadState::Error,
                    Some(err_msg.clone()),
                );
                return Err(err_msg.into());
            }
            r
        }
        Err(e) => {
            // reqwest Display 回显完整 URL（含签名 query）：先脱敏再记/再返回。
            let reason = http_err_reason(&e);
            let err_msg = if e.is_connect() {
                format!("无法连接下载服务器: {reason}")
            } else {
                format!("发送下载请求失败: {reason}")
            };
            log_download_fail(trace_meta, &reason);
            emit(
                0,
                0,
                0,
                yezi_model::models::DownloadState::Error,
                Some(err_msg.clone()),
            );
            return Err(err_msg.into());
        }
    };

    let total_bytes = resp.content_length().unwrap_or(0);

    let (mut tmp_guard, file) = match TempFileGuard::create_in(&temp_dir).await {
        Ok(file) => file,
        Err(error) => {
            let message = format!("创建临时文件失败: {error}");
            log_download_fail(trace_meta, &short_reason(&message));
            emit(
                0,
                0,
                0,
                yezi_model::models::DownloadState::Error,
                Some(message.clone()),
            );
            return Err(message.into());
        }
    };
    let tmp_path = tmp_guard.path().to_path_buf();

    let mut stream = resp.bytes_stream();

    let mut last_emit = Instant::now();
    let mut last_bytes: u64 = 0;

    let persist_result = persist_to_open_file(
        &mut stream,
        file,
        expected_sha256,
        chunk_timeout,
        cancel_rx.as_deref_mut(),
        |downloaded| {
            if last_emit.elapsed().as_millis() >= 200
                || (total_bytes > 0 && downloaded == total_bytes)
            {
                let elapsed_secs = last_emit.elapsed().as_secs_f64().max(0.001);
                let speed = ((downloaded - last_bytes) as f64 / elapsed_secs) as u64;

                emit(
                    downloaded,
                    total_bytes,
                    speed,
                    yezi_model::models::DownloadState::Downloading,
                    None,
                );

                last_emit = Instant::now();
                last_bytes = downloaded;
            }
        },
    )
    .await;

    if persist_result.is_err() {
        tmp_guard.cleanup().await;
    }
    let (downloaded, actual_hash) = match persist_result {
        Ok(ok) => ok,
        Err(PersistError::Cancelled { downloaded }) => {
            return Err(cancelled_download_err(
                trace_meta,
                downloaded,
                total_bytes,
                &mut emit,
            ));
        }
        Err(PersistError::Create(e)) => {
            let err_msg = format!("创建临时文件失败: {}", e);
            log_download_fail(trace_meta, &short_reason(&err_msg));
            emit(
                0,
                0,
                0,
                yezi_model::models::DownloadState::Error,
                Some(err_msg.clone()),
            );
            return Err(err_msg.into());
        }
        Err(PersistError::Stream { downloaded, source }) => {
            let reason = http_err_reason(&source);
            let err_msg = format!("下载数据流中断: {}", reason);
            log_download_fail(trace_meta, &reason);
            emit(
                downloaded,
                total_bytes,
                0,
                yezi_model::models::DownloadState::Error,
                Some(err_msg.clone()),
            );
            return Err(err_msg.into());
        }
        Err(PersistError::Timeout { downloaded }) => {
            let err_msg = format!(
                "下载超时：超过 {} 秒未接收到数据块，已中断连接",
                chunk_timeout.as_secs()
            );
            log_download_fail(trace_meta, &short_reason(&err_msg));
            emit(
                downloaded,
                total_bytes,
                0,
                yezi_model::models::DownloadState::Error,
                Some(err_msg.clone()),
            );
            return Err(err_msg.into());
        }
        Err(PersistError::Write {
            downloaded,
            source: e,
        }) => {
            let err_msg = format!("写入磁盘失败: {}", e);
            log_download_fail(trace_meta, &short_reason(&err_msg));
            emit(
                downloaded,
                total_bytes,
                0,
                yezi_model::models::DownloadState::Error,
                Some(err_msg.clone()),
            );
            return Err(err_msg.into());
        }
        Err(PersistError::Tampered {
            downloaded,
            expected,
            actual,
        }) => {
            let message = format!(
                "安全拦截：SHA-256 完整性校验不符！官方校验值: {}，实际下载文件: {}。已阻止潜在篡改软件的安装执行。",
                expected, actual
            );
            emit(
                downloaded,
                downloaded,
                0,
                yezi_model::models::DownloadState::Tampered,
                Some(message.clone()),
            );
            let mut ev = trace_meta.wide_event("verify failed", true);
            ev.dev("host", &dl_host);
            ev.error();
            return Err(DownloadFailure::Tampered(message));
        }
    };

    // Preserve an existing destination until the verified replacement is committed.
    let mut rename_ok = false;
    let mut last_rename_err: Option<std::io::Error> = None;
    for _ in 0..5 {
        if cancel_rx.as_deref().is_some_and(|rx| *rx.borrow()) {
            tmp_guard.cleanup().await;
            return Err(cancelled_download_err(
                trace_meta,
                downloaded,
                total_bytes,
                &mut emit,
            ));
        }
        match tokio::fs::rename(&tmp_path, &final_path).await {
            Ok(()) => {
                rename_ok = true;
                break;
            }
            Err(e) => {
                last_rename_err = Some(e);
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
    if rename_ok {
        tmp_guard.disarm();
    } else {
        tmp_guard.cleanup().await;
        let err_msg = format!(
            "写入磁盘失败: {}",
            last_rename_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "未知错误".to_string())
        );
        log_download_fail(trace_meta, &short_reason(&err_msg));
        emit(
            downloaded,
            total_bytes,
            0,
            yezi_model::models::DownloadState::Error,
            Some(err_msg.clone()),
        );
        return Err(err_msg.into());
    }

    let (verified_state, verified_msg) = verify_terminal_state(expected_sha256, &actual_hash);

    emit(
        downloaded,
        downloaded,
        0,
        verified_state,
        Some(verified_msg),
    );

    let mut done_ev = trace_meta.wide_event("done", true);
    done_ev
        .field("bytes", downloaded)
        .dev("host", &dl_host)
        .dev(
            "verified",
            verified_state == yezi_model::models::DownloadState::Verified,
        )
        .dev_url("url", download_url);
    done_ev.info();
    Ok((final_path, actual_hash))
}

#[cfg(test)]
mod tests {
    use super::TempFileGuard;

    #[test]
    fn temp_file_guard_removes_file_unless_disarmed() {
        let dir = tempfile::tempdir().unwrap();
        let dropped = dir.path().join("a.tmp");
        std::fs::write(&dropped, b"partial").unwrap();
        drop(TempFileGuard::new(dropped.clone()));
        assert!(!dropped.exists(), "未转正的临时文件必须被清理");

        let kept = dir.path().join("b.tmp");
        std::fs::write(&kept, b"done").unwrap();
        let mut guard = TempFileGuard::new(kept.clone());
        guard.disarm();
        drop(guard);
        assert!(kept.exists(), "disarm 后不得删除");

        // 文件从未创建（如在建文件前即被取消）时 Drop 不 panic。
        drop(TempFileGuard::new(dir.path().join("missing.tmp")));
    }

    #[tokio::test]
    async fn temp_file_guard_cleans_up_when_future_is_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path().join("cancel.tmp");
        let tmp2 = tmp.clone();
        let task = tokio::spawn(async move {
            let _guard = TempFileGuard::new(tmp2.clone());
            tokio::fs::write(&tmp2, b"partial").await.unwrap();
            std::future::pending::<()>().await;
        });
        while !tmp.exists() {
            tokio::task::yield_now().await;
        }
        task.abort();
        let _ = task.await;
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while tokio::fs::try_exists(&tmp).await.unwrap() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("取消 Future 后后台清理临时文件");
    }
    #[tokio::test(flavor = "current_thread")]
    async fn concurrent_staging_names_are_exclusive_and_cleanup_is_scoped() {
        use tokio::io::AsyncWriteExt;
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path();
        let foreign = directory.join("kept.tmp");
        tokio::fs::write(&foreign, b"not ours").await.unwrap();
        let collision = TempFileGuard::create_exact(&foreign).await.err().unwrap();
        assert_eq!(collision.kind(), std::io::ErrorKind::AlreadyExists);

        let mut queue = tokio::task::JoinSet::new();
        for payload in 0..24_u8 {
            let root = directory.to_owned();
            queue.spawn(async move {
                let (guard, mut file) = TempFileGuard::create_in(&root).await.unwrap();
                file.write_all(&[payload]).await.unwrap();
                file.flush().await.unwrap();
                (guard, payload)
            });
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut reserved = Vec::new();
        while let Some(item) = queue.join_next().await {
            let (file, payload) = item.unwrap();
            assert!(seen.insert(file.path().to_owned()));
            assert_eq!(file.path().parent(), Some(directory));
            assert_eq!(file.path().extension().unwrap(), "tmp");
            assert_eq!(tokio::fs::read(file.path()).await.unwrap(), [payload]);
            reserved.push(file);
        }
        for mut file in reserved {
            let path = file.path().to_owned();
            file.cleanup().await;
            assert!(!tokio::fs::try_exists(path).await.unwrap());
        }
        assert_eq!(seen.len(), 24);
        assert_eq!(tokio::fs::read(foreign).await.unwrap(), b"not ours");
    }

    use yezi_net::proxy::ProxySnapshot;
    use yezi_net::test_support::proxied_snapshot;

    #[test]
    fn download_pool_key_tracks_proxy_signature_and_bypass_hosts() {
        let direct = ProxySnapshot::direct();
        let proxied = proxied_snapshot("http://127.0.0.1:7890");
        let none: Vec<String> = Vec::new();
        // 自定义镜像 host 才改变豁免集合（默认镜像 host 已在默认豁免中，同池复用）。
        let mirror = vec!["mirror.example.com".to_string()];
        let default_mirror = vec![yezi_net::proxy::default_mirror_host()];
        assert_eq!(direct.signature(&none), direct.signature(&none));
        assert_ne!(direct.signature(&none), proxied.signature(&none));
        assert_ne!(proxied.signature(&none), proxied.signature(&mirror));
        assert_eq!(proxied.signature(&none), proxied.signature(&default_mirror));
        // 官方直连（无豁免）的键不含上游 forge host。
        assert!(!proxied.signature(&none).contains("github.com"));
    }

    #[tokio::test]
    async fn only_selected_github_mirror_skips_system_proxy_and_redirect_uses_proxy_again() {
        use yezi_net::test_support::{serve, Reply};
        let proxy = serve(|_| Reply::ok("proxy")).await;
        let mirror = serve(|request| {
            if request.contains("redirect.zip") {
                Reply::status("302 Found").header("Location", "http://cdn.example.net/final")
            } else {
                Reply::ok("mirror")
            }
        })
        .await;
        let snap = proxied_snapshot(&proxy.base);
        let run = |resolved: yezi_net::mirror::ResolvedDownloadUrl| {
            let mirror_addr = mirror
                .base
                .strip_prefix("http://")
                .unwrap()
                .parse()
                .unwrap();
            let client = yezi_net::client_registry::download_fixture_builder(
                &snap,
                &resolved.bypass_hosts(),
            )
            .resolve("mirror.example.org", mirror_addr)
            .build()
            .unwrap();
            // 只在本地回环夹具中用 HTTP 代替 TLS，保留真实的域名和重写路径。
            let request = client.get(resolved.url.replacen("https://", "http://", 1));
            async move { request.send().await.unwrap().text().await.unwrap() }
        };
        let github = "https://github.com/org/project/releases/download/v1/setup.zip";
        let mut manager = yezi_net::mirror::MirrorManager::new();
        assert_eq!(
            run(manager.rewrite_installer_asset_url_resolved(github)).await,
            "proxy"
        );
        assert!(manager.set_active_mirror("https://mirror.example.org"));
        assert_eq!(
            run(manager.rewrite_installer_asset_url_resolved(github)).await,
            "mirror"
        );
        assert_eq!(
            run(manager.rewrite_installer_asset_url_resolved("https://gitlab.com/pkg.zip")).await,
            "proxy"
        );
        assert_eq!(
            run(manager.rewrite_installer_asset_url_resolved(
                "https://github.com/org/project/redirect.zip"
            ))
            .await,
            "proxy"
        );
        assert!(manager.set_active_mirror("direct"));
        assert_eq!(
            run(manager.rewrite_installer_asset_url_resolved(github)).await,
            "proxy"
        );
        assert_eq!(mirror.hits(), 2);
        assert!(mirror.requests()[0].starts_with("GET /https://github.com/"));
        assert_eq!(proxy.hits(), 4);
        assert!(proxy.requests()[2].starts_with("GET http://cdn.example.net/final "));
    }

    async fn spawn_one_shot_http(
        status_line: &'static str,
        body: Vec<u8>,
    ) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits_bg = std::sync::Arc::clone(&hits);

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                hits_bg.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut req_buf = [0u8; 1024];
                let _ = sock.read(&mut req_buf).await;
                let headers = format!(
                    "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    status_line,
                    body.len()
                );
                let _ = sock.write_all(headers.as_bytes()).await;
                let _ = sock.write_all(&body).await;
                let _ = sock.shutdown().await;
            }
        });

        (format!("http://{}/pkg.bin", addr), hits)
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(bytes))
    }

    #[tokio::test]
    async fn download_with_progress_verified_and_local_sha256_skip() {
        let payload = b"yezi-verified-installer-payload".to_vec();
        let expected = sha256_hex(&payload);
        let (url, hits) = spawn_one_shot_http("200 OK", payload.clone()).await;

        let dir = tempfile::tempdir().unwrap();
        let bypass = vec!["127.0.0.1".to_string()];
        let mut statuses = Vec::new();
        let (path, hash) = super::download_with_progress_core(
            super::DownloadRequest {
                task_id: "owner/app",
                download_url: &url,
                bypass_proxy_hosts: &bypass,
                asset_name: "app-1.0.0.zip",
                expected_sha256: Some(&expected),
                custom_download_dir: Some(dir.path()),
            },
            |_, _, _, status, _| statuses.push(status.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(hash, expected);
        assert_eq!(std::fs::read(&path).unwrap(), payload);
        assert_eq!(statuses.last().map(String::as_str), Some("verified"));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        // 二次下载同 SHA-256 资产：本地命中零网络跳过（hits 不递增）
        let mut skip_statuses = Vec::new();
        let (path2, hash2) = super::download_with_progress_core(
            super::DownloadRequest {
                task_id: "owner/app",
                download_url: &url,
                bypass_proxy_hosts: &bypass,
                asset_name: "app-1.0.0.zip",
                expected_sha256: Some(&expected),
                custom_download_dir: Some(dir.path()),
            },
            |done, total, _, status, _| {
                if skip_statuses.is_empty() {
                    assert_eq!((done, total), (0, 0));
                }
                skip_statuses.push(status.to_string());
            },
        )
        .await
        .unwrap();
        assert_eq!(path2, path);
        assert_eq!(hash2, expected);
        assert_eq!(skip_statuses, vec!["verifying", "verified"]);
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "local SHA-256 match must skip HTTP completely"
        );
    }

    #[tokio::test]
    async fn stale_cache_does_not_publish_complete_before_redownload() {
        let dir = tempfile::tempdir().unwrap();
        let payload = vec![1_u8; 128 * 1024];
        let expected = sha256_hex(&payload);
        let (url, _) = spawn_one_shot_http("200 OK", payload.clone()).await;
        let local = dir.path().join("fixture.deb");
        std::fs::write(&local, b"stale").unwrap();
        let mut frames = Vec::new();
        let (path, _) = super::download_with_progress_core(
            super::DownloadRequest {
                task_id: "fixture",
                download_url: &url,
                bypass_proxy_hosts: &["127.0.0.1".to_string()],
                asset_name: "fixture.deb",
                expected_sha256: Some(&expected),
                custom_download_dir: Some(dir.path()),
            },
            |done, total, _, status, _| frames.push((status.to_string(), done, total)),
        )
        .await
        .unwrap();
        assert_eq!(path, local);
        assert_eq!(std::fs::read(path).unwrap(), payload);
        assert_eq!(frames[0], ("verifying".into(), 0, 0));
        assert_eq!(frames[1], ("downloading".into(), 0, 0));
        assert!(frames.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        assert_eq!(frames.last().unwrap().0, "verified");
    }

    #[tokio::test]
    async fn download_with_progress_blocks_tampered_sha256_and_cleans_tmp() {
        let payload = b"tampered-bytes".to_vec();
        let wrong_sha = sha256_hex(b"expected-official-bytes");
        let (url, _) = spawn_one_shot_http("200 OK", payload).await;

        let dir = tempfile::tempdir().unwrap();
        let bypass = vec!["127.0.0.1".to_string()];
        let mut statuses = Vec::new();
        let err = super::download_with_progress_core(
            super::DownloadRequest {
                task_id: "owner/app",
                download_url: &url,
                bypass_proxy_hosts: &bypass,
                asset_name: "app-bad.zip",
                expected_sha256: Some(&wrong_sha),
                custom_download_dir: Some(dir.path()),
            },
            |_, _, _, status, _| statuses.push(status.to_string()),
        )
        .await
        .expect_err("SHA-256 mismatch must fail");

        assert!(err.contains("安全拦截"), "{err}");
        assert!(statuses.iter().any(|s| s == "tampered"));
        // 目录中既无最终文件，也无残留 `.tmp`
        let remaining: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().collect();
        assert!(
            remaining.is_empty(),
            "tampered download must leave no files"
        );
    }

    #[tokio::test]
    async fn download_with_progress_unverified_and_http_error_emit_expected_states() {
        let payload = b"unverified-ok-bytes".to_vec();
        let expected = sha256_hex(&payload);
        let (ok_url, _) = spawn_one_shot_http("200 OK", payload).await;

        let dir = tempfile::tempdir().unwrap();
        let bypass = vec!["127.0.0.1".to_string()];
        let mut ok_statuses = Vec::new();
        let (_, hash) = super::download_with_progress_core(
            super::DownloadRequest {
                task_id: "owner/unv",
                download_url: &ok_url,
                bypass_proxy_hosts: &bypass,
                asset_name: "unv.zip",
                expected_sha256: None,
                custom_download_dir: Some(dir.path()),
            },
            |_, _, _, status, _| ok_statuses.push(status.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(hash, expected);
        assert_eq!(
            ok_statuses.last().map(String::as_str),
            Some("completed_unverified")
        );

        let (err_url, _) = spawn_one_shot_http("404 Not Found", b"missing".to_vec()).await;
        let mut err_statuses = Vec::new();
        let err = super::download_with_progress_core(
            super::DownloadRequest {
                task_id: "owner/miss",
                download_url: &err_url,
                bypass_proxy_hosts: &bypass,
                asset_name: "miss.zip",
                expected_sha256: None,
                custom_download_dir: Some(dir.path()),
            },
            |_, _, _, status, _| err_statuses.push(status.to_string()),
        )
        .await
        .expect_err("HTTP 404 must fail");
        assert!(err.contains("404"), "{err}");
        assert_eq!(err_statuses.last().map(String::as_str), Some("error"));
    }

    #[tokio::test]
    async fn cancellation_is_scoped_to_the_command_that_was_clicked() {
        let reg = super::DownloadRegistry::new();
        super::with_download_attempt(Some(42), async {
            let (guard, rx) = reg.register("X/Tool");
            assert_eq!(reg.snapshot()[0].attempt_id, Some(42));
            assert!(!reg.cancel_attempt("x/tool", Some(41)));
            assert!(!*rx.borrow());
            assert!(reg.cancel_attempt("x/tool", Some(42)));
            drop(guard);
            assert!(*rx.borrow());
            assert!(!reg.cancel_attempt("x/tool", Some(42)));
        })
        .await;
    }

    #[tokio::test]
    async fn cancel_before_registration_is_consumed_only_by_its_attempt() {
        let registry = super::DownloadRegistry::new();
        assert!(registry.cancel_attempt("Owner/App", Some(7)));
        for (app, id, cancelled) in [
            ("owner/other", 7, false),
            ("owner/app", 6, false),
            ("owner/app", 7, true),
            ("owner/app", 8, false),
        ] {
            super::with_download_attempt(Some(id), async {
                let (_guard, rx) = registry.register(app);
                assert_eq!(*rx.borrow(), cancelled);
            })
            .await;
        }
    }

    #[test]
    fn download_registry_cancel_and_aba_guard() {
        let reg = super::DownloadRegistry::new();
        assert!(!reg.cancel("owner/app"));

        let (g1, rx1) = reg.register("Owner/App");
        let (g2, rx2) = reg.register("https://github.com/owner/app");
        // 旧守卫 Drop 不得删除同名新任务的取消句柄
        drop(g1);
        assert!(reg.cancel("owner/app"));
        assert!(*rx2.borrow(), "newer task receiver must observe cancel");
        assert!(
            !*rx1.borrow(),
            "old task receiver must not receive newer cancel"
        );

        drop(g2);
        assert!(!reg.cancel("owner/app"), "dropped guard removes entry");
    }

    #[tokio::test]
    async fn external_commit_marks_only_the_exact_inactive_pending_snapshot() {
        use yezi_model::models::{DownloadProgressPayload, DownloadState};
        let reg = super::DownloadRegistry::new();
        let app = "acme/tool";
        let (g, _) = super::with_download_attempt(Some(77), async { reg.register(app) }).await;
        reg.record_progress(&DownloadProgressPayload {
            task_id: app.into(),
            attempt_id: Some(77),
            file_name: Some("app.msi".into()),
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bytes_per_sec: 0,
            state: DownloadState::RestartRequired,
            message: None,
        });
        reg.settle_external_check(app, "app.msi", Some(77), true);
        assert!(!reg.snapshot()[0].install_reconciled);
        drop(g);
        reg.settle_external_check(app, "old.msi", Some(77), true);
        reg.settle_external_check(app, "app.msi", Some(76), true);
        assert!(!reg.snapshot()[0].install_reconciled);
        reg.settle_external_check(app, "app.msi", Some(77), true);
        assert!(reg.snapshot()[0].install_reconciled);
        assert_eq!(reg.snapshot()[0].state, DownloadState::Verified);
        // Delayed delivery for this retired transfer is not another install
        // decision. A newly registered attempt, however, starts unconfirmed.
        let mut late = reg.snapshot()[0].progress.clone();
        for state in [
            DownloadState::Error,
            DownloadState::RestartRequired,
            DownloadState::Verifying,
        ] {
            late.state = state;
            reg.record_progress(&late);
            let task = &reg.snapshot()[0];
            assert!(task.install_reconciled);
            assert_eq!(task.state, DownloadState::Verified);
        }
        let (_guard, _) = super::with_download_attempt(Some(78), async { reg.register(app) }).await;
        reg.record_progress(&late);
        let fresh = &reg.snapshot()[0];
        assert_eq!(fresh.attempt_id, Some(78));
        assert!(!fresh.install_reconciled);
        assert_eq!(fresh.state, DownloadState::Downloading);
    }

    #[test]
    fn download_registry_snapshot_preserves_inflight_and_terminal_tasks() {
        let reg = super::DownloadRegistry::new();
        let (_g_live, _rx_live) = reg.register("acme/inflight");
        reg.record_progress(&yezi_model::models::DownloadProgressPayload {
            attempt_id: None,
            task_id: "acme/inflight".to_string(),
            downloaded_bytes: 256,
            total_bytes: 1024,
            speed_bytes_per_sec: 128,
            state: yezi_model::models::DownloadState::Downloading,
            message: None,
            file_name: Some("inflight.zip".to_string()),
        });

        let (g_done, _rx_done) = reg.register("acme/finished");
        reg.record_progress(&yezi_model::models::DownloadProgressPayload {
            attempt_id: None,
            task_id: "acme/finished".to_string(),
            downloaded_bytes: 512,
            total_bytes: 512,
            speed_bytes_per_sec: 0,
            state: yezi_model::models::DownloadState::Verified,
            message: Some("ok".to_string()),
            file_name: Some("finished.exe".to_string()),
        });
        drop(g_done);

        let snap = reg.snapshot();
        assert_eq!(snap.len(), 2);
        let done = snap.iter().find(|t| t.task_id == "acme/finished").unwrap();
        assert!(done.is_terminal());
        assert_eq!(done.downloaded_bytes, 512);
        let live = snap.iter().find(|t| t.task_id == "acme/inflight").unwrap();
        assert!(!live.is_terminal());
        assert_eq!(live.downloaded_bytes, 256);
    }

    #[tokio::test]
    async fn download_with_progress_cancel_mid_stream_cleans_tmp_and_emits_cancelled() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        let tx_bg = tx.clone();

        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut req_buf = [0u8; 1024];
                let _ = sock.read(&mut req_buf).await;
                let headers =
                    "HTTP/1.1 200 OK\r\nContent-Length: 1024\r\nConnection: close\r\n\r\n";
                let _ = sock.write_all(headers.as_bytes()).await;
                let _ = sock.write_all(b"partial-chunk").await;
                let _ = sock.flush().await;
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                let _ = tx_bg.send(true);
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let url = format!("http://{}/slow.exe", addr);
        let bypass = vec!["127.0.0.1".to_string()];
        let mut statuses = Vec::new();
        let err = super::download_with_progress_inner(
            super::DownloadRequest {
                task_id: "owner/slow",
                download_url: &url,
                bypass_proxy_hosts: &bypass,
                asset_name: "slow.exe",
                expected_sha256: None,
                custom_download_dir: Some(dir.path()),
            },
            Some(&mut rx),
            |_, _, _, status, _| statuses.push(status.to_string()),
        )
        .await
        .expect_err("cancelled download must return Err");

        assert!(
            matches!(err, super::DownloadFailure::Cancelled(ref msg) if msg.starts_with(super::DOWNLOAD_CANCELLED_MARKER)),
            "{err:?}"
        );
        assert_eq!(statuses.last().map(String::as_str), Some("cancelled"));
        let remaining: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().collect();
        assert!(remaining.is_empty(), "cancelled download must delete .tmp");
    }

    #[tokio::test]
    async fn cancelling_fully_written_staging_file_prevents_publication() {
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("ownerpkg_asset.bin");
        std::fs::create_dir(&destination).unwrap(); // real retryable rename barrier
        let bytes = b"complete staging payload";
        let hash = sha256_hex(bytes);
        let (url, hits) = spawn_one_shot_http("200 OK", bytes.to_vec()).await;
        let bypass = vec!["127.0.0.1".to_string()];
        let (tx, mut rx) = tokio::sync::watch::channel(false);
        let job = super::download_with_progress_inner(
            super::DownloadRequest {
                task_id: "owner/pkg",
                download_url: &url,
                bypass_proxy_hosts: &bypass,
                asset_name: "asset.bin",
                expected_sha256: Some(&hash),
                custom_download_dir: Some(dir.path()),
            },
            Some(&mut rx),
            |_, _, _, _, _| {},
        );
        let cancel = async {
            loop {
                let is_staged = std::fs::read_dir(dir.path())
                    .unwrap()
                    .flatten()
                    .any(|entry| {
                        entry.path().extension().is_some_and(|ext| ext == "tmp")
                            && std::fs::read(entry.path())
                                .is_ok_and(|data| data.as_slice() == bytes)
                    });
                if is_staged {
                    break;
                }
                tokio::task::yield_now().await;
            }
            tx.send(true).unwrap(); // one cancellation, after all bytes are on disk
                                    // Keep the barrier until the worker acknowledges the cancellation.
        };
        let (result, ()) =
            tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(job, cancel) })
                .await
                .unwrap();
        assert!(
            matches!(result, Err(super::DownloadFailure::Cancelled(_))),
            "{result:?}"
        );
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(destination.is_dir());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn redirects_slow_chunks_body_idle_and_connect_failure_keep_distinct_outcomes() {
        use std::time::Duration;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use yezi_model::models::DownloadState;

        const BLOCK: usize = 256 * 1024;
        const COUNT: usize = 10;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (release_body, mut hold_body) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            for expected in ["/redirect", "/slow", "/stalled-body"] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 1024];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(std::str::from_utf8(&buf[..n])
                    .unwrap()
                    .starts_with(&format!("GET {expected} ")));
                match expected {
                    "/redirect" => {
                        socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: /slow\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                    }
                    "/slow" => {
                        tokio::time::sleep(Duration::from_millis(120)).await;
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            BLOCK * COUNT
                        );
                        socket.write_all(header.as_bytes()).await.unwrap();
                        let block = vec![b'x'; BLOCK];
                        for _ in 0..COUNT {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            socket.write_all(&block).await.unwrap();
                        }
                    }
                    _ => {
                        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nx").await.unwrap();
                        (&mut hold_body).await.unwrap();
                    }
                }
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let bypass = vec!["127.0.0.1".to_owned()];
        let request = |url| super::DownloadRequest {
            task_id: "tool",
            download_url: url,
            bypass_proxy_hosts: &bypass,
            asset_name: "asset",
            expected_sha256: None,
            custom_download_dir: Some(dir.path()),
        };
        let idle = Duration::from_millis(700);
        let mut terminal = None;
        let url1 = format!("http://{addr}/redirect");
        let (path, _) = super::download_with_idle_timeout(
            request(&url1),
            None,
            |_, _, _, state, _| terminal = Some(state),
            idle,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), vec![b'x'; BLOCK * COUNT]);
        let url2 = format!("http://{addr}/stalled-body");
        let err = super::download_with_idle_timeout(
            request(&url2),
            None,
            |_, _, _, state, _| terminal = Some(state),
            idle,
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, super::DownloadFailure::Failed(ref msg) if msg.contains("数据块")),
            "{err:?}"
        );
        assert_eq!(terminal, Some(DownloadState::Error));
        assert_eq!(std::fs::read(&path).unwrap(), vec![b'x'; BLOCK * COUNT]);
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        release_body.send(()).unwrap();
        server.await.unwrap();
        // Windows can take several seconds to report a refused loopback connection.
        // Use the normal connection budget so the short body timer cannot win here.
        let err = super::download_with_progress_inner(request(&url2), None, |_, _, _, _, _| {})
            .await
            .unwrap_err();
        assert!(
            matches!(err, super::DownloadFailure::Failed(ref msg) if msg.contains("无法连接")),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn stalled_response_headers_fail_without_an_external_cancel() {
        use std::time::Duration;
        use tokio::io::AsyncReadExt;
        use yezi_model::models::DownloadState;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/stalled", listener.local_addr().unwrap());
        let (accepted, reached) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 1024];
            assert!(socket.read(&mut buf).await.unwrap() > 0);
            accepted.send(()).unwrap();
            while socket.read(&mut buf).await.unwrap_or(0) > 0 {}
        });
        let dir = tempfile::tempdir().unwrap();
        let mut final_state = None;
        let bypass = ["127.0.0.1".into()];
        let download = super::download_with_idle_timeout(
            super::DownloadRequest {
                task_id: "fixture",
                download_url: &url,
                bypass_proxy_hosts: &bypass,
                asset_name: "fixture.zip",
                expected_sha256: None,
                custom_download_dir: Some(dir.path()),
            },
            None,
            |_, _, _, state, _| final_state = Some(state),
            Duration::from_millis(350),
        );
        let (_, result) = tokio::time::timeout(Duration::from_secs(8), async {
            tokio::join!(reached, download)
        })
        .await
        .expect("stalled response did not terminate");
        assert!(
            matches!(result, Err(super::DownloadFailure::Failed(ref text)) if text.contains("响应头超时"))
        );
        assert_eq!(final_state, Some(DownloadState::Error));
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        tokio::time::timeout(Duration::from_secs(3), server)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn download_client_does_not_apply_whole_request_timeout() {
        // 确保 `build_download_client` 只设建连超时而不设整包总超时（流式分片持续到达时不中断）。
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut req_buf = [0u8; 1024];
                let _ = sock.read(&mut req_buf).await;
                let _ = sock
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                let _ = sock.write_all(b"12345").await;
                let _ = sock.flush().await;
                tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                let _ = sock.write_all(b"67890").await;
                let _ = sock.shutdown().await;
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let url = format!("http://{}/chunked.bin", addr);
        let bypass = vec!["127.0.0.1".to_string()];
        let (path, _) = super::download_with_progress_core(
            super::DownloadRequest {
                task_id: "owner/chunked",
                download_url: &url,
                bypass_proxy_hosts: &bypass,
                asset_name: "chunked.bin",
                expected_sha256: None,
                custom_download_dir: Some(dir.path()),
            },
            |_, _, _, _, _| {},
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"1234567890");
    }
}
