//! 当前发布文件的下载和导出。文件先存入应用私有目录，核对后再写到用户选定的位置。
//!
//! 与 APK 安装互不相通：不写下载回执、安装会话或已装记录，所用的键也不能选中 APK。
//! 任务只属于本次运行，启动后首次访问任务表时清空私有目录。
use super::{
    catalog_detail::browse::files::{self, Source},
    private_file::{check_basis, storage_error, valid_id, Fault, STORAGE},
};
use crate::{
    models::{AssetChecksum, ReleaseAsset},
    repositories::detail_service,
    runtime::CoreRuntime,
    AppState,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    future::Future,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::watch;
use yezi_net::transfer::{self, PrivateError};

type Result<T> = std::result::Result<T, &'static str>;
const STALE: &str = "file_changed";
const PART: &str = "transfer.part";
/// 壳只按任务编号读取这个文件，不接收路径。
const READY: &str = "ready.bin";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StartExport {
    app_id: String,
    file_key: String,
    attempt_id: String,
    previous_attempt_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Downloading,
    /// 已在私有目录，等待选择保存位置。
    Ready,
    Saving,
    Saved,
    Cancelled,
    Failed,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Digest {
    Pending,
    Verified,
    /// 发布方没有提供摘要，只记录实际值。
    Unverified,
    Mismatch,
    Conflict,
    Unavailable,
}

#[derive(Debug, Clone, Serialize)]
struct Task {
    attempt_id: String,
    app_id: String,
    file_key: String,
    file_name: String,
    release_repo: String,
    version: String,
    status: Status,
    received: u64,
    total: Option<u64>,
    sha256: Option<String>,
    digest: Digest,
    reason: Option<&'static str>,
    /// 登录时读取、不能证明公开的发布仓。记录所属的账号会话，会话结束后任务一并消失。
    #[serde(skip)]
    account: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportSnapshot {
    revision: u64,
    tasks: Vec<Task>,
}

/// 交给壳写出的文件。`attempt_id` 定位私有文件，`file_name` 只作为建议名称。
#[derive(Debug, Clone)]
pub struct ExportFile {
    pub attempt_id: String,
    pub file_name: String,
    pub bytes: u64,
    /// 本次保存的编号。取消只作用于这一次，同一文件可以再次保存。
    pub save: u64,
}

/// 系统选择器和写入的结果，由壳按实际写出的字节填写。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SaveReceipt {
    Saved {
        bytes: u64,
        sha256: String,
    },
    Cancelled,
    /// 用户选了已有内容的文档，没有改动它。
    Occupied,
    Unwritable,
    NoSpace,
    Unavailable,
}

impl Task {
    fn busy(&self) -> bool {
        matches!(self.status, Status::Downloading | Status::Saving)
    }

    fn fault(&mut self, fault: Fault) -> &'static str {
        let reason = fault.reason();
        match fault {
            Fault::Conflict => self.digest = Digest::Conflict,
            Fault::Unavailable => self.digest = Digest::Unavailable,
            Fault::Mismatch(actual) => {
                self.digest = Digest::Mismatch;
                self.sha256 = Some(actual);
            }
            Fault::Other(_) => {}
        }
        reason
    }

    fn fail(&mut self, reason: &'static str) {
        self.status = match reason {
            "network_failed" | "no_space" | STORAGE | "interrupted" => Status::Failed,
            _ => Status::Blocked,
        };
        self.reason = Some(reason);
    }
}

#[derive(Default)]
pub(crate) struct Registry {
    revision: u64,
    tasks: Vec<Task>,
    running: HashMap<String, watch::Sender<bool>>,
    saves: u64,
    saving: HashMap<String, Save>,
}

/// 正在进行的一次保存。复核期间也能取消，此时还没有打开系统选择器。
struct Save {
    number: u64,
    cancelled: bool,
}

fn root(state: &AppState) -> PathBuf {
    state.data_dir.join("file-exports")
}

fn discard(dir: &Path) {
    // 不跟随链接，也不递归删除未知文件。
    if dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        for name in [PART, READY] {
            let _ = fs::remove_file(dir.join(name));
        }
        let _ = fs::remove_dir(dir);
    }
}

/// 按本机详情重新得到文件来源。`fresh` 要求详情仍在有效期内。
fn resolve(
    state: &AppState,
    app: &str,
    key: &str,
    fresh: bool,
) -> Result<(files::Inventory, Source)> {
    let detail = detail_service::cached_app_detail(state, app)
        .map_err(|_| STALE)?
        .filter(|row| !fresh || row.is_stale != Some(true))
        .ok_or(STALE)?;
    let repo = state
        .db()
        .map_err(|_| STORAGE)?
        .release_source(app)
        .map_err(|_| STALE)?;
    let inventory = files::inventory(state, app, &repo, &detail)
        .map_err(|_| STALE)?
        .ok_or(STALE)?;
    let source = inventory.source(key).cloned().ok_or(STALE)?;
    Ok((inventory, source))
}

impl Registry {
    fn access<T>(state: &AppState, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mut guard = state.file_exports.lock().map_err(|_| STORAGE)?;
        if guard.is_none() {
            let root = root(state);
            fs::create_dir_all(&root).map_err(storage_error)?;
            if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                return Err(STORAGE);
            }
            for entry in fs::read_dir(&root).map_err(storage_error)?.flatten() {
                if entry.file_name().to_str().is_some_and(valid_id) {
                    discard(&entry.path());
                }
            }
            *guard = Some(Self::default());
        }
        let registry = guard.as_mut().expect("initialized registry");
        registry.forget_other_accounts(state);
        f(registry)
    }

    fn forget_other_accounts(&mut self, state: &AppState) {
        let current = state.signals.auth_generation();
        let gone = |task: &Task| {
            task.account.is_some_and(|account| account != current) && task.status != Status::Saving
        };
        while let Some(i) = self.tasks.iter().position(gone) {
            let id = self.tasks.remove(i).attempt_id;
            if let Some(signal) = self.running.remove(&id) {
                signal.send_replace(true);
            }
            discard(&root(state).join(id));
            self.revision += 1;
        }
    }

    fn snapshot(&self) -> ExportSnapshot {
        ExportSnapshot {
            revision: self.revision,
            tasks: self.tasks.clone(),
        }
    }

    fn begin(
        &mut self,
        state: &Arc<AppState>,
        req: StartExport,
    ) -> Result<(Attempt, files::Inventory, Source, ExportSnapshot)> {
        let id = req.attempt_id;
        if !valid_id(&id) || req.file_key.len() != 64 {
            return Err(STALE);
        }
        let app = super::require_app_id(&req.app_id).map_err(|_| STALE)?;
        if !req.app_id.eq_ignore_ascii_case(&app) {
            return Err(STALE);
        }
        let prev = self
            .tasks
            .iter()
            .position(|t| t.app_id == app && t.file_key == req.file_key);
        // 请求可能在页面关闭后才到达，只接受看到过当前任务的那一次。
        if self.tasks.iter().any(|t| t.attempt_id == id)
            || prev.is_some_and(|i| self.tasks[i].busy())
            || prev.map(|i| &self.tasks[i].attempt_id) != req.previous_attempt_id.as_ref()
        {
            return Err("already_started");
        }
        let (inventory, source) = resolve(state, &app, &req.file_key, true)?;
        let dir = root(state).join(&id);
        fs::create_dir(&dir).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                "already_started"
            } else {
                storage_error(e)
            }
        })?;
        if let Some(i) = prev {
            let old = self.tasks.remove(i);
            discard(&root(state).join(old.attempt_id));
        }
        let task = Task {
            attempt_id: id.clone(),
            app_id: app,
            file_key: req.file_key,
            file_name: source.asset.name.clone(),
            release_repo: source.repo.clone(),
            version: source.version.clone(),
            status: Status::Downloading,
            received: 0,
            total: (source.asset.size_bytes > 0).then_some(source.asset.size_bytes),
            sha256: None,
            digest: Digest::Pending,
            reason: None,
            account: source.unproven.then(|| state.signals.auth_generation()),
        };
        let (sender, stop) = watch::channel(false);
        self.running.insert(id, sender);
        self.tasks.insert(0, task.clone());
        self.revision += 1;
        let attempt = Attempt {
            state: state.clone(),
            task,
            dir,
            stop,
            trace: yezi_net::z_log::new_trace_id(),
            started: std::time::Instant::now(),
        };
        Ok((attempt, inventory, source, self.snapshot()))
    }

    fn update(&mut self, id: &str, from: Status, f: impl FnOnce(&mut Task)) -> bool {
        let Some(task) = self
            .tasks
            .iter_mut()
            .find(|t| t.attempt_id == id && t.status == from)
        else {
            return false;
        };
        f(task);
        self.revision += 1;
        true
    }

    fn progress(state: &AppState, id: &str, received: u64, total: u64) -> bool {
        Self::access(state, |r| {
            Ok(r.update(id, Status::Downloading, |task| {
                task.received = received;
                task.total = (total > 0).then_some(total).or(task.total);
            }))
        })
        .unwrap_or(false)
    }

    /// 取消正在进行的保存，文件仍留在私有目录。返回需要由壳中止写入的那一次。
    fn stop_saving(&mut self, id: &str) -> Option<u64> {
        let save = self.saving.get_mut(id)?;
        save.cancelled = true;
        Some(save.number)
    }

    /// 取消下载，或放弃已下载但未保存的文件。不影响正在进行的保存。
    fn cancel(&mut self, state: &AppState, id: &str) {
        if let Some(signal) = self.running.remove(id) {
            signal.send_replace(true);
        }
        let stop = |task: &mut Task| {
            task.status = Status::Cancelled;
            task.reason = None;
        };
        if self.update(id, Status::Downloading, stop) || self.update(id, Status::Ready, stop) {
            discard(&root(state).join(id));
        }
    }
}

struct Attempt {
    state: Arc<AppState>,
    task: Task,
    dir: PathBuf,
    stop: watch::Receiver<bool>,
    trace: String,
    started: std::time::Instant,
}

impl Attempt {
    async fn run<F: Future<Output = std::result::Result<(u64, String), PrivateError>>>(
        &mut self,
        source: Source,
        checksum: impl Future<Output = (Option<String>, AssetChecksum)>,
        fetch: impl FnOnce(ReleaseAsset, PathBuf, watch::Receiver<bool>) -> F,
    ) -> Result<()> {
        let mut asset = source.asset;
        let mut stop = self.stop.clone();
        let (sha256, basis) = tokio::select! {
            biased;
            _ = transfer::wait_cancelled(Some(&mut stop)) => return Err("cancelled"),
            found = checksum => found,
        };
        check_basis(basis, sha256.as_deref()).map_err(|fault| self.task.fault(fault))?;
        asset.sha256 = sha256;
        let proven = asset.sha256.is_some();
        let size = asset.size_bytes;
        let part = self.dir.join(PART);
        let (received, sha) = fetch(asset, part.clone(), self.stop.clone())
            .await
            .map_err(|err| self.task.fault(err.into()))?;
        if received == 0 || (size > 0 && received != size) {
            return Err("network_failed");
        }
        self.task.received = received;
        self.task.total = Some(received);
        self.task.sha256 = Some(sha);
        self.task.digest = if proven {
            Digest::Verified
        } else {
            Digest::Unverified
        };
        fs::rename(part, self.dir.join(READY)).map_err(storage_error)
    }

    fn finish(mut self, result: Result<()>) {
        match result {
            Ok(()) => self.task.status = Status::Ready,
            Err("cancelled") => self.task.status = Status::Cancelled,
            Err(reason) => self.task.fail(reason),
        }
        self.settle();
    }

    fn settle(&mut self) {
        let task = self.task.clone();
        let _ = Registry::access(&self.state, |r| {
            r.running.remove(&task.attempt_id);
            // 已取消的任务不会被晚到的结果改写。
            r.update(&task.attempt_id, Status::Downloading, |entry| {
                let (received, total) = (entry.received, entry.total);
                *entry = task.clone();
                if entry.received == 0 {
                    entry.received = received;
                    entry.total = total;
                }
            });
            let kept = r
                .tasks
                .iter()
                .any(|t| t.attempt_id == task.attempt_id && t.status == Status::Ready);
            if !kept {
                discard(&self.dir);
            }
            Ok(())
        });
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        // 运行时关闭或任务中断时也要结束状态并清掉半成品。
        if self.task.status == Status::Downloading {
            self.task.fail("interrupted");
            self.settle();
        }
        let mut event = yezi_net::z_log::WideEvent::new("download", "export_finished")
            .with_started(self.started);
        event.field("t", &self.trace);
        event.field("result", format_args!("{:?}", self.task.status));
        match self.task.reason {
            Some(reason) => {
                event.field("reason", reason);
                event.warn();
            }
            None => event.info(),
        }
    }
}

/// 写出期间持有。没有收到结果就结束时，文件退回等待保存。
struct Saving {
    state: Arc<AppState>,
    id: String,
    trace: String,
    started: std::time::Instant,
    open: bool,
}

impl Saving {
    fn settle(mut self, f: impl FnOnce(&mut Task)) {
        self.open = false;
        self.apply(f);
    }

    fn apply(&self, f: impl FnOnce(&mut Task)) {
        let _ = Registry::access(&self.state, |r| {
            r.saving.remove(&self.id);
            r.update(&self.id, Status::Saving, |task| {
                f(task);
                self.log(task);
            });
            if r.tasks
                .iter()
                .any(|t| t.attempt_id == self.id && t.status != Status::Ready)
            {
                discard(&root(&self.state).join(&self.id));
            }
            Ok(())
        });
    }

    fn cancelled(&self) -> bool {
        Registry::access(&self.state, |r| {
            Ok(r.saving.get(&self.id).is_none_or(|save| save.cancelled))
        })
        .unwrap_or(true)
    }

    fn log(&self, task: &Task) {
        let mut event =
            yezi_net::z_log::WideEvent::new("download", "export_saved").with_started(self.started);
        event.field("t", &self.trace);
        event.field("result", format_args!("{:?}", task.status));
        match task.reason {
            Some(reason) => {
                event.field("reason", reason);
                event.warn();
            }
            None => event.info(),
        }
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        if self.open {
            self.apply(|task| {
                task.status = Status::Ready;
                task.reason = Some("save_interrupted");
            });
        }
    }
}

async fn save<F: Future<Output = Option<SaveReceipt>>>(
    state: Arc<AppState>,
    id: String,
    write: impl FnOnce(ExportFile) -> F,
    notify: &impl Fn(),
) -> Result<()> {
    let (task, number) = Registry::access(&state, |r| {
        let task = r
            .tasks
            .iter()
            .find(|t| t.attempt_id == id && t.status == Status::Ready)
            .cloned()
            .ok_or(STALE)?;
        r.update(&id, Status::Ready, |task| {
            task.status = Status::Saving;
            task.reason = None;
        });
        r.saves += 1;
        let number = r.saves;
        r.saving.insert(
            id.clone(),
            Save {
                number,
                cancelled: false,
            },
        );
        Ok((task, number))
    })?;
    let saving = Saving {
        state: state.clone(),
        id: id.clone(),
        trace: yezi_net::z_log::new_trace_id(),
        started: std::time::Instant::now(),
        open: true,
    };
    notify();
    let checked = {
        let (state, task) = (state.clone(), task.clone());
        let path = root(&state).join(&id).join(READY);
        tokio::task::spawn_blocking(move || {
            // 换版后不能把旧版文件当成当前发布导出；离线时按本机最后一次详情核对。
            resolve(&state, &task.app_id, &task.file_key, false)?;
            let intact = path.symlink_metadata().is_ok_and(|m| m.is_file())
                && transfer::sha256_of_file_blocking(&path).is_ok_and(|(bytes, sha)| {
                    bytes == task.received && Some(&sha) == task.sha256.as_ref()
                });
            intact.then_some(()).ok_or(STALE)
        })
        .await
        .unwrap_or(Err(STORAGE))
    };
    if let Err(reason) = checked {
        saving.settle(|task| task.fail(reason));
        return Err(reason);
    }
    // 复核要读完整个文件，期间的取消不再打开选择器。之后的取消由壳按编号处理。
    if saving.cancelled() {
        saving.settle(|task| task.status = Status::Ready);
        return Ok(());
    }
    let receipt = write(ExportFile {
        attempt_id: id,
        file_name: task.file_name.clone(),
        bytes: task.received,
        save: number,
    })
    .await;
    saving.settle(|entry| {
        (entry.status, entry.reason) = match receipt {
            Some(SaveReceipt::Saved { bytes, sha256 })
                if bytes == task.received && Some(&sha256) == task.sha256.as_ref() =>
            {
                (Status::Saved, None)
            }
            Some(SaveReceipt::Saved { .. }) => (Status::Ready, Some("save_incomplete")),
            Some(SaveReceipt::Cancelled) => (Status::Ready, None),
            Some(SaveReceipt::Occupied) => (Status::Ready, Some("target_occupied")),
            Some(SaveReceipt::Unwritable) => (Status::Ready, Some("target_unwritable")),
            Some(SaveReceipt::NoSpace) => (Status::Ready, Some("target_no_space")),
            Some(SaveReceipt::Unavailable) => (Status::Ready, Some("picker_unavailable")),
            None => (Status::Ready, Some("save_interrupted")),
        };
    });
    Ok(())
}

impl CoreRuntime {
    pub async fn file_exports(&self) -> Result<ExportSnapshot> {
        let state = self.state.clone();
        self.tokio
            .spawn_blocking(move || Registry::access(&state, |r| Ok(r.snapshot())))
            .await
            .map_err(|_| STORAGE)?
    }

    pub async fn start_file_export(
        self: &Arc<Self>,
        request: StartExport,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<ExportSnapshot> {
        let core = self.clone();
        self.tokio
            .spawn_blocking(move || {
                let (mut attempt, inventory, source, snapshot) =
                    Registry::access(&core.state, |r| r.begin(&core.state, request))?;
                let accepted = core.spawn_observer(Box::pin(async move {
                    let state = attempt.state.clone();
                    let id = attempt.task.attempt_id.clone();
                    let asked = source.clone();
                    let result = attempt
                        .run(
                            source,
                            state.scope(inventory.checksum(&asked)),
                            |asset, path, stop| {
                                let (state, id, notify) = (&state, &id, &notify);
                                state.scope(async move {
                                    transfer::download_for_export(
                                        &asset,
                                        &state.mirror,
                                        &path,
                                        stop,
                                        |received, total, _| {
                                            if Registry::progress(state, id, received, total) {
                                                notify();
                                            }
                                        },
                                    )
                                    .await
                                })
                            },
                        )
                        .await;
                    let _ = tokio::task::spawn_blocking(move || attempt.finish(result)).await;
                    notify();
                }));
                accepted.then_some(snapshot).ok_or("session_stopped")
            })
            .await
            .map_err(|_| STORAGE)?
    }

    pub async fn cancel_file_export(&self, id: String) -> Result<ExportSnapshot> {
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

    /// 取消正在进行的保存，文件仍可再次保存。返回的编号与 [`ExportFile::save`] 对应，由壳中止写入。
    pub async fn stop_saving_export(&self, id: String) -> Result<(Option<u64>, ExportSnapshot)> {
        if !valid_id(&id) {
            return Err(STALE);
        }
        let state = self.state.clone();
        self.tokio
            .spawn_blocking(move || {
                Registry::access(&state, |r| Ok((r.stop_saving(&id), r.snapshot())))
            })
            .await
            .map_err(|_| STORAGE)?
    }

    /// 复核私有文件后交给 `write` 写出，只有写出的字节与已核对的文件一致才算保存成功。
    pub async fn save_file_export<F>(
        &self,
        id: String,
        write: impl FnOnce(ExportFile) -> F + Send + 'static,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> Result<ExportSnapshot>
    where
        F: Future<Output = Option<SaveReceipt>> + Send + 'static,
    {
        if !valid_id(&id) {
            return Err(STALE);
        }
        let state = self.state.clone();
        self.tokio
            .spawn(async move {
                let result = save(state.clone(), id, write, &notify).await;
                notify();
                result?;
                Registry::access(&state, |r| Ok(r.snapshot()))
            })
            .await
            .map_err(|_| STORAGE)?
    }
}

#[cfg(test)]
mod tests;
