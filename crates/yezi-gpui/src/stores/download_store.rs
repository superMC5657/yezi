//! 全局下载/安装/仅下载任务状态域：消费 `CoreEvent::DownloadProgress` 与 `resync_snapshot()`。

use std::collections::HashMap;
use std::path::PathBuf;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{DownloadProgressPayload, DownloadTask};
use yezi_core::services::DownloadAssetResult;

/// 下载任务发起模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DownloadTaskMode {
    #[default]
    Install,
    Update,
    DownloadOnly,
}

/// 下载任务生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadTaskStatus {
    Downloading,
    Installing,
    Completed,
    Cancelled,
    Error,
}

impl DownloadTaskStatus {
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Downloading | Self::Installing)
    }

    pub const fn is_terminal(self) -> bool {
        !self.is_active()
    }
}

/// [`DownloadStore::mark_error`] 的收尾结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskFailureOutcome {
    /// 记为 `Error`，调用方应提示失败。
    Error,
    /// 用户取消导致的失败，保持 `Cancelled`，调用方不应弹出失败提示。
    Cancelled,
    /// 无对应任务。
    Missing,
}

impl TaskFailureOutcome {
    pub const fn is_user_cancel(self) -> bool {
        matches!(self, Self::Cancelled)
    }
}

/// 构造任务时的可选应用元数据。
#[derive(Debug, Clone, Default)]
pub struct DownloadTaskMeta {
    pub app_name: String,
    pub icon: Option<String>,
    pub icon_bg: Option<String>,
}

/// 单条下载/安装任务视图模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadTaskItem {
    pub app_id: String,
    pub raw_app_id: String,
    pub app_name: String,
    pub icon: Option<String>,
    pub icon_bg: Option<String>,
    pub asset_name: String,
    pub mode: DownloadTaskMode,
    pub status: DownloadTaskStatus,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub message: Option<String>,
    pub is_cancelling: bool,
    pub custom_install_dir: Option<PathBuf>,
    pub file_path: Option<PathBuf>,
    pub sha256: Option<String>,
    pub verified: Option<bool>,
    pub last_core_state: Option<String>,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 全局下载任务容器。
#[derive(Debug, Clone, Default)]
pub struct DownloadStore {
    tasks: Vec<DownloadTaskItem>,
    index_by_id: HashMap<String, usize>,
}

impl DownloadStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tasks(&self) -> &[DownloadTaskItem] {
        &self.tasks
    }

    pub fn get(&self, id: &str) -> Option<&DownloadTaskItem> {
        let key = canonical_lookup_id(id);
        let idx = *self.index_by_id.get(&key)?;
        self.tasks.get(idx)
    }

    pub fn active_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.status.is_active()).count()
    }

    fn rebuild_index(&mut self) {
        self.index_by_id.clear();
        for (idx, item) in self.tasks.iter().enumerate() {
            self.index_by_id.insert(item.app_id.clone(), idx);
        }
    }

    fn upsert(&mut self, key: String, item: DownloadTaskItem) {
        if let Some(&idx) = self.index_by_id.get(&key) {
            self.tasks[idx] = item;
        } else {
            self.tasks.insert(0, item);
            self.rebuild_index();
        }
    }

    /// 发起新下载/安装任务。
    pub fn begin_task(
        &mut self,
        raw_id: &str,
        mode: DownloadTaskMode,
        asset_name: Option<&str>,
        custom_install_dir: Option<PathBuf>,
        meta: DownloadTaskMeta,
    ) {
        let key = canonical_lookup_id(raw_id);
        if key.is_empty() {
            return;
        }
        let app_name = if meta.app_name.trim().is_empty() {
            raw_id.split('/').next_back().unwrap_or(raw_id).to_string()
        } else {
            meta.app_name
        };
        let item = DownloadTaskItem {
            app_id: key.clone(),
            raw_app_id: raw_id.to_string(),
            app_name,
            icon: meta.icon,
            icon_bg: meta.icon_bg,
            asset_name: asset_name.unwrap_or_default().to_string(),
            mode,
            status: DownloadTaskStatus::Downloading,
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bytes_per_sec: 0,
            message: None,
            is_cancelling: false,
            custom_install_dir,
            file_path: None,
            sha256: None,
            verified: None,
            last_core_state: Some("downloading".to_string()),
            started_at_ms: now_millis(),
            finished_at_ms: None,
        };
        self.upsert(key, item);
    }

    pub fn remove_task(&mut self, id: &str) {
        let key = canonical_lookup_id(id);
        if self.index_by_id.contains_key(&key) {
            self.tasks.retain(|t| t.app_id != key);
            self.rebuild_index();
        }
    }

    /// 仅下载任务完成：记录落盘文件与校验结论；已被用户取消的任务保持 `Cancelled`。
    pub fn mark_completed(&mut self, id: &str, res: &DownloadAssetResult) {
        let key = canonical_lookup_id(id);
        let Some(&idx) = self.index_by_id.get(&key) else {
            return;
        };
        let item = &mut self.tasks[idx];
        if item.status == DownloadTaskStatus::Cancelled {
            return;
        }
        if !res.file_name.is_empty() {
            item.asset_name = res.file_name.clone();
        }
        item.status = DownloadTaskStatus::Completed;
        item.speed_bytes_per_sec = 0;
        item.is_cancelling = false;
        item.file_path = Some(PathBuf::from(&res.file_path));
        item.sha256 = Some(res.sha256.clone());
        item.verified = Some(res.verified);
        item.finished_at_ms = Some(now_millis());
    }

    /// 安装 / 更新成功收尾：解除活跃态并标记 `Completed`；已被用户取消的任务保持 `Cancelled`。
    pub fn mark_install_succeeded(&mut self, id: &str) {
        let key = canonical_lookup_id(id);
        let Some(&idx) = self.index_by_id.get(&key) else {
            return;
        };
        let item = &mut self.tasks[idx];
        if item.status == DownloadTaskStatus::Cancelled {
            return;
        }
        item.status = DownloadTaskStatus::Completed;
        item.speed_bytes_per_sec = 0;
        item.is_cancelling = false;
        item.message = None;
        if item.total_bytes > 0 {
            item.downloaded_bytes = item.total_bytes;
        }
        item.last_core_state = Some("completed".to_string());
        item.finished_at_ms = Some(now_millis());
    }

    pub fn mark_cancelled(&mut self, id: &str) {
        let key = canonical_lookup_id(id);
        let Some(&idx) = self.index_by_id.get(&key) else {
            return;
        };
        let item = &mut self.tasks[idx];
        item.status = DownloadTaskStatus::Cancelled;
        item.speed_bytes_per_sec = 0;
        item.is_cancelling = false;
        item.message = None;
        item.finished_at_ms = Some(now_millis());
    }

    /// 失败收尾：用户已发起取消（`is_cancelling`）或核心已上报 `cancelled` 时记为 `Cancelled`，
    /// 不被随后到达的失败结果覆写为 `Error`。
    pub fn mark_error(&mut self, id: &str, message: impl Into<String>) -> TaskFailureOutcome {
        let key = canonical_lookup_id(id);
        let Some(&idx) = self.index_by_id.get(&key) else {
            return TaskFailureOutcome::Missing;
        };
        let item = &self.tasks[idx];
        if item.status == DownloadTaskStatus::Cancelled || item.is_cancelling {
            self.mark_cancelled(id);
            return TaskFailureOutcome::Cancelled;
        }
        let item = &mut self.tasks[idx];
        item.status = DownloadTaskStatus::Error;
        item.speed_bytes_per_sec = 0;
        item.is_cancelling = false;
        item.message = Some(message.into());
        item.finished_at_ms = Some(now_millis());
        TaskFailureOutcome::Error
    }

    pub fn set_cancelling(&mut self, id: &str, cancelling: bool) {
        let key = canonical_lookup_id(id);
        if let Some(&idx) = self.index_by_id.get(&key) {
            let item = &mut self.tasks[idx];
            if item.status == DownloadTaskStatus::Downloading {
                item.is_cancelling = cancelling;
            }
        }
    }

    pub fn dismiss_task(&mut self, id: &str) {
        let key = canonical_lookup_id(id);
        self.tasks
            .retain(|item| item.app_id != key || item.status.is_active());
        self.rebuild_index();
    }

    pub fn clear_finished(&mut self) {
        self.tasks.retain(|item| item.status.is_active());
        self.rebuild_index();
    }

    /// 消费实时 `CoreEvent::DownloadProgress`。
    pub fn apply_progress(&mut self, payload: &DownloadProgressPayload, meta: DownloadTaskMeta) {
        let key = canonical_lookup_id(&payload.task_id);
        if key.is_empty() {
            return;
        }
        let now = now_millis();
        let mut item = self
            .index_by_id
            .get(&key)
            .and_then(|&idx| self.tasks.get(idx))
            .cloned()
            .unwrap_or_else(|| {
                let app_name = if meta.app_name.trim().is_empty() {
                    payload
                        .task_id
                        .split('/')
                        .next_back()
                        .unwrap_or(&payload.task_id)
                        .to_string()
                } else {
                    meta.app_name
                };
                DownloadTaskItem {
                    app_id: key.clone(),
                    raw_app_id: payload.task_id.clone(),
                    app_name,
                    icon: meta.icon,
                    icon_bg: meta.icon_bg,
                    asset_name: payload.file_name.clone().unwrap_or_default(),
                    mode: DownloadTaskMode::Install,
                    status: DownloadTaskStatus::Downloading,
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    speed_bytes_per_sec: 0,
                    message: None,
                    is_cancelling: false,
                    custom_install_dir: None,
                    file_path: None,
                    sha256: None,
                    verified: None,
                    last_core_state: None,
                    started_at_ms: now,
                    finished_at_ms: None,
                }
            });

        if let Some(ref name) = payload.file_name {
            if !name.is_empty() {
                item.asset_name = name.clone();
            }
        }
        item.last_core_state = Some(payload.state.clone());

        let user_cancelled = item.status == DownloadTaskStatus::Cancelled;
        match payload.state.as_str() {
            // 用户取消后迟到的进度帧不得把任务复活为活跃态。
            "downloading" | "installing" | "error" | "tampered" if user_cancelled => {}
            "downloading" => {
                item.status = DownloadTaskStatus::Downloading;
                item.downloaded_bytes = payload.downloaded_bytes;
                item.total_bytes = payload.total_bytes;
                item.speed_bytes_per_sec = payload.speed_bytes_per_sec;
                if payload.message.is_some() {
                    item.message = payload.message.clone();
                }
            }
            "installing" => {
                item.status = DownloadTaskStatus::Installing;
                item.is_cancelling = false;
                item.speed_bytes_per_sec = 0;
                item.message = payload.message.clone();
            }
            "cancelled" => {
                item.status = DownloadTaskStatus::Cancelled;
                item.is_cancelling = false;
                item.speed_bytes_per_sec = 0;
                item.message = payload.message.clone();
                item.finished_at_ms = Some(now);
            }
            "error" | "tampered" => {
                item.status = DownloadTaskStatus::Error;
                item.is_cancelling = false;
                item.speed_bytes_per_sec = 0;
                item.message = payload.message.clone();
                item.finished_at_ms = Some(now);
            }
            // verified / completed_unverified：记录校验结论；若尚在途则保留进度直至收尾或 resync 接管。
            "verified" | "completed_unverified" => {
                item.verified = Some(payload.state == "verified");
                if payload.downloaded_bytes > 0 {
                    item.downloaded_bytes = payload.downloaded_bytes;
                }
                if payload.total_bytes > 0 {
                    item.total_bytes = payload.total_bytes;
                }
                item.speed_bytes_per_sec = 0;
                if payload.message.is_some() {
                    item.message = payload.message.clone();
                }
            }
            _ => {}
        }

        self.upsert(key, item);
    }

    /// 收到 `RecvError::Lagged` 后按 `RuntimeSnapshot::downloads` 重建任务列表，保留全部在途与终态任务。
    pub fn apply_resync_snapshot(
        &mut self,
        snapshot_tasks: &[DownloadTask],
        meta_for: impl Fn(&str) -> DownloadTaskMeta,
    ) {
        for task in snapshot_tasks {
            let key = canonical_lookup_id(&task.task_id);
            if key.is_empty() {
                continue;
            }
            let meta = meta_for(&key);
            let existing = self
                .index_by_id
                .get(&key)
                .and_then(|&idx| self.tasks.get(idx))
                .cloned();
            let now = now_millis();

            let (status, verified, finished_at_ms) = match task.state.as_str() {
                "downloading" => (DownloadTaskStatus::Downloading, None, None),
                "installing" => (DownloadTaskStatus::Installing, None, None),
                "verified" => (
                    DownloadTaskStatus::Completed,
                    Some(true),
                    Some(
                        (task.updated_at.max(0) as u64)
                            .saturating_mul(1000)
                            .max(now),
                    ),
                ),
                "completed_unverified" => (
                    DownloadTaskStatus::Completed,
                    Some(false),
                    Some(
                        (task.updated_at.max(0) as u64)
                            .saturating_mul(1000)
                            .max(now),
                    ),
                ),
                "cancelled" => (
                    DownloadTaskStatus::Cancelled,
                    None,
                    Some(
                        (task.updated_at.max(0) as u64)
                            .saturating_mul(1000)
                            .max(now),
                    ),
                ),
                "error" | "tampered" => (
                    DownloadTaskStatus::Error,
                    None,
                    Some(
                        (task.updated_at.max(0) as u64)
                            .saturating_mul(1000)
                            .max(now),
                    ),
                ),
                _ => (DownloadTaskStatus::Downloading, None, None),
            };

            let app_name = existing
                .as_ref()
                .map(|e| e.app_name.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| (!meta.app_name.trim().is_empty()).then_some(meta.app_name))
                .unwrap_or_else(|| {
                    task.task_id
                        .split('/')
                        .next_back()
                        .unwrap_or(&task.task_id)
                        .to_string()
                });

            let item = DownloadTaskItem {
                app_id: key.clone(),
                raw_app_id: task.task_id.clone(),
                app_name,
                icon: existing.as_ref().and_then(|e| e.icon.clone()).or(meta.icon),
                icon_bg: existing
                    .as_ref()
                    .and_then(|e| e.icon_bg.clone())
                    .or(meta.icon_bg),
                asset_name: task
                    .file_name
                    .clone()
                    .or_else(|| existing.as_ref().map(|e| e.asset_name.clone()))
                    .unwrap_or_default(),
                mode: existing
                    .as_ref()
                    .map(|e| e.mode)
                    .unwrap_or(DownloadTaskMode::Install),
                status,
                downloaded_bytes: task.downloaded_bytes,
                total_bytes: task.total_bytes,
                speed_bytes_per_sec: task.speed_bytes_per_sec,
                message: task
                    .message
                    .clone()
                    .or_else(|| existing.as_ref().and_then(|e| e.message.clone())),
                is_cancelling: false,
                custom_install_dir: existing.as_ref().and_then(|e| e.custom_install_dir.clone()),
                file_path: existing.as_ref().and_then(|e| e.file_path.clone()),
                sha256: existing.as_ref().and_then(|e| e.sha256.clone()),
                verified: verified.or_else(|| existing.as_ref().and_then(|e| e.verified)),
                last_core_state: Some(task.state.clone()),
                started_at_ms: existing
                    .as_ref()
                    .map(|e| e.started_at_ms)
                    .unwrap_or((task.updated_at.max(0) as u64).saturating_mul(1000)),
                finished_at_ms,
            };
            self.upsert(key, item);
        }
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    fn progress(id: &str, state: &str) -> DownloadProgressPayload {
        DownloadProgressPayload {
            task_id: id.to_string(),
            downloaded_bytes: 10,
            total_bytes: 100,
            speed_bytes_per_sec: 5,
            state: state.to_string(),
            message: Some("core failure".to_string()),
            file_name: None,
        }
    }

    fn begin(ds: &mut DownloadStore, id: &str, mode: DownloadTaskMode) {
        ds.begin_task(id, mode, Some("app.zip"), None, DownloadTaskMeta::default());
    }

    #[test]
    fn install_success_and_failure_release_active_state() {
        let mut ds = DownloadStore::new();
        begin(&mut ds, "acme/ok", DownloadTaskMode::Install);
        ds.apply_progress(
            &progress("acme/ok", "installing"),
            DownloadTaskMeta::default(),
        );
        ds.mark_install_succeeded("acme/ok");
        let task = ds.get("acme/ok").unwrap();
        assert_eq!(task.status, DownloadTaskStatus::Completed);
        assert_eq!(task.downloaded_bytes, task.total_bytes);

        begin(&mut ds, "acme/bad", DownloadTaskMode::Update);
        assert_eq!(ds.mark_error("acme/bad", "boom"), TaskFailureOutcome::Error);
        assert_eq!(
            ds.get("acme/bad").unwrap().status,
            DownloadTaskStatus::Error
        );
        assert_eq!(ds.active_count(), 0);
        assert_eq!(
            ds.mark_error("acme/missing", "x"),
            TaskFailureOutcome::Missing
        );
    }

    #[test]
    fn user_cancel_is_not_overwritten_by_error_or_late_frames() {
        let mut ds = DownloadStore::new();
        begin(&mut ds, "acme/a", DownloadTaskMode::Install);
        ds.set_cancelling("acme/a", true);
        let outcome = ds.mark_error("acme/a", "aborted");
        assert!(outcome.is_user_cancel());
        assert_eq!(
            ds.get("acme/a").unwrap().status,
            DownloadTaskStatus::Cancelled
        );

        // Core reported `cancelled` first, then the install future failed.
        begin(&mut ds, "acme/b", DownloadTaskMode::Install);
        ds.apply_progress(
            &progress("acme/b", "cancelled"),
            DownloadTaskMeta::default(),
        );
        assert!(ds.mark_error("acme/b", "aborted").is_user_cancel());
        ds.apply_progress(
            &progress("acme/b", "downloading"),
            DownloadTaskMeta::default(),
        );
        ds.apply_progress(&progress("acme/b", "error"), DownloadTaskMeta::default());
        ds.mark_install_succeeded("acme/b");
        assert_eq!(
            ds.get("acme/b").unwrap().status,
            DownloadTaskStatus::Cancelled
        );
        assert_eq!(ds.active_count(), 0);

        // Retrying restarts the lifecycle.
        begin(&mut ds, "acme/b", DownloadTaskMode::Install);
        assert_eq!(
            ds.get("acme/b").unwrap().status,
            DownloadTaskStatus::Downloading
        );
    }

    #[test]
    fn removing_gated_active_task_unlocks_card() {
        let mut ds = DownloadStore::new();
        begin(&mut ds, "acme/gated", DownloadTaskMode::Install);
        ds.dismiss_task("acme/gated");
        assert!(ds.get("acme/gated").is_some(), "dismiss keeps active tasks");
        ds.remove_task("acme/gated");
        assert!(ds.get("acme/gated").is_none());
    }
}
