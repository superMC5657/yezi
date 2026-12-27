//! 全局下载/安装/仅下载任务状态域：消费 `CoreEvent::DownloadProgress` 与 `resync_snapshot()`。

use std::collections::HashMap;
use std::path::PathBuf;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{DownloadProgressPayload, DownloadState, DownloadTask, InstallPlacement};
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
    Pending,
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
    /// 发起任务时用户显式指定的资产；自动选包的任务为 `None`，安装/更新重试据此原样复现选包。
    pub requested_asset: Option<String>,
    pub(crate) expected_version: Option<String>,
    pub(crate) quick_install: bool,
    pub(crate) release_target: Option<yezi_core::models::SharedReleaseTarget>,
    pub(crate) expected_install_dir: Option<String>,
    /// Stored only on a local command, never inferred from progress or a snapshot.
    pub(crate) observed_package_choice: Option<String>,
    pub mode: DownloadTaskMode,
    pub status: DownloadTaskStatus,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub message: Option<String>,
    pub package_failure: Option<yezi_core::services::PackageCommandReport>,
    pub cancellation_stage: Option<yezi_core::services::CancellationStage>,
    pub is_cancelling: bool,
    pub custom_install_dir: Option<PathBuf>,
    pub placement: InstallPlacement,
    pub file_path: Option<PathBuf>,
    pub sha256: Option<String>,
    pub source_token: Option<String>,
    pub verified: Option<bool>,
    /// 最近一次收到的核心侧状态（进度帧或 resync 快照）。
    pub last_core_state: Option<DownloadState>,
    pub started_at_ms: u64,
    pub finished_at_ms: Option<u64>,
    /// 命令回调与事件泵独立调度。收尾后只有 begin_task 能开启下一轮。
    pub(crate) command_finished: bool,
    pub(crate) attempt_id: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardTaskPhase {
    Busy(&'static str),
    Inspect(&'static str),
}
impl DownloadTaskItem {
    /// Compact status for the existing card action, not a second task model.
    pub(crate) fn card_phase(&self) -> Option<CardTaskPhase> {
        use CardTaskPhase::{Busy, Inspect};
        use DownloadState as S;
        Some(match self.status {
            _ if self.is_tampered() => Inspect("card_task.blocked"),
            DownloadTaskStatus::Error => Inspect(match self.mode {
                DownloadTaskMode::Install => "card_task.install_failed",
                DownloadTaskMode::Update => "card_task.update_failed",
                DownloadTaskMode::DownloadOnly => "installed.download_status_failed",
            }),
            DownloadTaskStatus::Pending => {
                Inspect(if self.last_core_state == Some(S::RestartRequired) {
                    "card_task.restart"
                } else {
                    "card_task.check"
                })
            }
            DownloadTaskStatus::Installing => Busy("app.installing"),
            DownloadTaskStatus::Downloading => Busy(if self.is_cancelling {
                "installed.download_status_cancelling"
            } else {
                match self.last_core_state {
                    Some(S::Verifying) => "installed.download_status_verifying",
                    Some(S::Verified) => "detail.install.hash_verified",
                    Some(S::CompletedUnverified) => "card_task.transferred",
                    _ => "detail.install.downloading",
                }
            }),
            _ => return None,
        })
    }

    pub(crate) fn cancellation_key(stage: yezi_core::services::CancellationStage) -> &'static str {
        use yezi_core::services::CancellationStage::*;
        match stage {
            Download => "toast.download_cancelled",
            Authorization => "toast.authorization_cancelled",
            Installer => "toast.install_cancelled",
        }
    }

    /// Keep the receipt for late events. Successful installs are already in My Apps.
    pub(crate) fn visible_in_downloads(&self) -> bool {
        self.status != DownloadTaskStatus::Completed
            || self.mode == DownloadTaskMode::DownloadOnly
            || self.attempt_id.is_none()
    }

    pub(crate) fn is_tampered(&self) -> bool {
        self.last_core_state == Some(DownloadState::Tampered)
    }

    pub(crate) fn transfer_percent(&self) -> Option<u8> {
        (self.status == DownloadTaskStatus::Downloading
            && self.last_core_state == Some(DownloadState::Downloading)
            && self.total_bytes > 0
            && !self.is_cancelling)
            .then(|| {
                ((u128::from(self.downloaded_bytes) * 100 / u128::from(self.total_bytes)).min(100))
                    as u8
            })
    }

    /// Null while transfer is indeterminate; an installation step may follow a
    /// completed transfer even when the originating source did not give a size.
    pub(crate) fn accessible_transfer_percent(&self) -> Option<f64> {
        self.transfer_fraction()
            .filter(|p| self.total_bytes > 0 || *p >= 1.0)
            .map(|p| f64::from(p) * 100.0)
    }

    /// 只表示文件传输进度。未知总量保留空轨道，失败和取消只显示状态。
    pub(crate) fn transfer_fraction(&self) -> Option<f32> {
        if self.is_tampered() {
            return None;
        }
        match self.status {
            DownloadTaskStatus::Cancelled
            | DownloadTaskStatus::Error
            | DownloadTaskStatus::Pending => None,
            DownloadTaskStatus::Installing | DownloadTaskStatus::Completed => Some(1.0),
            DownloadTaskStatus::Downloading => match self.last_core_state {
                Some(DownloadState::Verifying) if self.total_bytes == 0 => Some(0.0),
                Some(
                    DownloadState::Verifying
                    | DownloadState::Verified
                    | DownloadState::CompletedUnverified,
                ) => Some(1.0),
                _ if self.total_bytes == 0 => Some(0.0),
                _ => Some((self.downloaded_bytes as f64 / self.total_bytes as f64).min(1.0) as f32),
            },
        }
    }

    /// 快照只含最新一帧，安装帧可能缺少校验结果。迟到帧只能补缺，不能回退进度或终态。
    fn merge_late_metadata(&mut self, payload: &DownloadProgressPayload) -> Option<bool> {
        let mut changed = false;
        let mut list_changed = false;
        if self.asset_name.is_empty() {
            if let Some(name) = payload.file_name.as_ref().filter(|n| !n.is_empty()) {
                self.asset_name.clone_from(name);
                list_changed = true;
            }
        }
        if self.verified.is_none()
            && matches!(
                payload.state,
                DownloadState::Verified | DownloadState::CompletedUnverified
            )
        {
            self.verified = Some(payload.state == DownloadState::Verified);
            changed = true;
        }
        if self.command_finished
            && self.status == DownloadTaskStatus::Completed
            && self.total_bytes == 0
            && payload.total_bytes > 0
        {
            self.total_bytes = payload.total_bytes;
            self.downloaded_bytes = payload.total_bytes;
            changed = true;
        }
        if !self.command_finished && self.message.is_none() && payload.message.is_some() {
            self.message.clone_from(&payload.message);
            changed = true;
        }
        if self.status == DownloadTaskStatus::Error
            && payload.state == DownloadState::Tampered
            && self.last_core_state != Some(DownloadState::Tampered)
        {
            self.last_core_state = Some(DownloadState::Tampered);
            changed = true;
        }
        (changed || list_changed).then_some(list_changed)
    }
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
    next_attempt: u64,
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

    /// Bind progress to a command, not to the app forever. Only untagged
    /// legacy snapshots may create a task without a local invocation.
    pub(crate) fn begin_command(
        &mut self,
        raw_id: &str,
        mode: DownloadTaskMode,
        asset_name: Option<&str>,
        custom_install_dir: Option<PathBuf>,
        placement: InstallPlacement,
        meta: DownloadTaskMeta,
    ) -> u64 {
        self.begin_task(raw_id, mode, asset_name, custom_install_dir, meta);
        self.next_attempt = self.next_attempt.wrapping_add(1);
        let index = self.index_by_id[&canonical_lookup_id(raw_id)];
        self.tasks[index].attempt_id = Some(self.next_attempt);
        self.tasks[index].placement = placement;
        self.next_attempt
    }

    pub(crate) fn remember_install_request(
        &mut self,
        id: &str,
        attempt: u64,
        request: Option<&yezi_core::installer::InstallRequest>,
        release_target: Option<yezi_core::models::SharedReleaseTarget>,
    ) {
        if let Some(index) = self.index_by_id.get(&canonical_lookup_id(id)).copied() {
            let task = &mut self.tasks[index];
            if task.attempt_id == Some(attempt) {
                task.release_target = release_target;
                if let Some(request) = request {
                    task.quick_install = request.quick_install;
                    task.expected_install_dir
                        .clone_from(&request.expected_install_dir);
                    task.expected_version.clone_from(&request.expected_version);
                    task.observed_package_choice = request
                        .binding_token
                        .clone()
                        .filter(|t| t.starts_with("appx-choice:"));
                }
            }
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
            requested_asset: asset_name
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string),
            expected_version: None,
            quick_install: false,
            release_target: None,
            expected_install_dir: None,
            observed_package_choice: None,
            mode,
            status: DownloadTaskStatus::Downloading,
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bytes_per_sec: 0,
            message: None,
            package_failure: None,
            cancellation_stage: None,
            is_cancelling: false,
            custom_install_dir,
            placement: InstallPlacement::Portable,
            file_path: None,
            sha256: None,
            source_token: None,
            verified: None,
            last_core_state: Some(DownloadState::Downloading),
            started_at_ms: now_millis(),
            finished_at_ms: None,
            command_finished: false,
            attempt_id: None,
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
        if item.status == DownloadTaskStatus::Cancelled || item.is_tampered() {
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
        item.source_token.clone_from(&res.source_token);
        item.verified = Some(res.verified);
        item.finished_at_ms = Some(now_millis());
        item.command_finished = true;
    }

    /// 安装 / 更新成功收尾：解除活跃态并标记 `Completed`；已被用户取消的任务保持 `Cancelled`。
    pub fn mark_install_succeeded(&mut self, id: &str) {
        let key = canonical_lookup_id(id);
        let Some(&idx) = self.index_by_id.get(&key) else {
            return;
        };
        let item = &mut self.tasks[idx];
        if item.status == DownloadTaskStatus::Cancelled || item.is_tampered() {
            return;
        }
        item.status = DownloadTaskStatus::Completed;
        item.speed_bytes_per_sec = 0;
        item.is_cancelling = false;
        item.message = None;
        if item.total_bytes > 0 {
            item.downloaded_bytes = item.total_bytes;
        }
        item.finished_at_ms = Some(now_millis());
        item.command_finished = true;
    }

    pub fn mark_cancelled(&mut self, id: &str) {
        self.mark_cancelled_at_stage(id, None);
    }

    pub(crate) fn mark_cancelled_at_stage(
        &mut self,
        id: &str,
        stage: Option<yezi_core::services::CancellationStage>,
    ) {
        let key = canonical_lookup_id(id);
        let Some(&idx) = self.index_by_id.get(&key) else {
            return;
        };
        let item = &mut self.tasks[idx];
        if item.last_core_state == Some(DownloadState::Tampered) {
            item.status = DownloadTaskStatus::Error;
        } else {
            item.status = DownloadTaskStatus::Cancelled;
            item.message = None;
            item.cancellation_stage = stage;
        }
        item.speed_bytes_per_sec = 0;
        item.is_cancelling = false;
        item.finished_at_ms = Some(now_millis());
        item.command_finished = true;
    }

    /// New commands use typed cancellation receipts. An attempted cancellation
    /// alone cannot turn a genuine error into a cancellation.
    pub(crate) fn mark_command_error(
        &mut self,
        id: &str,
        error: &yezi_core::AppError,
    ) -> TaskFailureOutcome {
        let key = canonical_lookup_id(id);
        if let Some(&idx) = self.index_by_id.get(&key) {
            let item = &mut self.tasks[idx];
            if !item.is_tampered() {
                use yezi_core::services::InstallerOperation;
                let operation = match item.mode {
                    DownloadTaskMode::Install => InstallerOperation::Install,
                    DownloadTaskMode::Update => InstallerOperation::Update,
                    DownloadTaskMode::DownloadOnly => InstallerOperation::Download,
                };
                item.package_failure =
                    yezi_core::services::package_command_report(error, operation);
            }
        }
        if matches!(error, yezi_core::AppError::IntegrityMismatch(_)) {
            let key = canonical_lookup_id(id);
            if let Some(&idx) = self.index_by_id.get(&key) {
                let item = &mut self.tasks[idx];
                item.last_core_state = Some(DownloadState::Tampered);
                item.is_cancelling = false;
                item.status = DownloadTaskStatus::Error;
                item.message = Some(yezi_core::services::user_error_detail(error));
            }
        }
        self.mark_error(id, yezi_core::services::user_error_detail(error))
    }

    pub fn mark_pending(&mut self, id: &str, restart: bool) {
        let Some(&idx) = self.index_by_id.get(&canonical_lookup_id(id)) else {
            return;
        };
        let item = &mut self.tasks[idx];
        if item.is_tampered() {
            return;
        }
        item.status = DownloadTaskStatus::Pending;
        item.last_core_state = Some(if restart {
            DownloadState::RestartRequired
        } else {
            DownloadState::InstallNeedsVerification
        });
        item.speed_bytes_per_sec = 0;
        item.message = None;
        item.is_cancelling = false;
        item.finished_at_ms = Some(now_millis());
        item.command_finished = true;
    }

    pub fn mark_error(&mut self, id: &str, message: impl Into<String>) -> TaskFailureOutcome {
        let key = canonical_lookup_id(id);
        let Some(&idx) = self.index_by_id.get(&key) else {
            return TaskFailureOutcome::Missing;
        };
        let item = &self.tasks[idx];
        if item.status == DownloadTaskStatus::Cancelled
            || (item.attempt_id.is_none() && item.is_cancelling)
        {
            self.mark_cancelled(id);
            return TaskFailureOutcome::Cancelled;
        }
        let item = &mut self.tasks[idx];
        item.status = DownloadTaskStatus::Error;
        item.speed_bytes_per_sec = 0;
        item.is_cancelling = false;
        if item.last_core_state != Some(DownloadState::Tampered) || item.message.is_none() {
            item.message = Some(message.into());
        }
        item.finished_at_ms = Some(now_millis());
        item.command_finished = true;
        TaskFailureOutcome::Error
    }

    pub fn set_cancelling(&mut self, id: &str, cancelling: bool) {
        let key = canonical_lookup_id(id);
        if let Some(&idx) = self.index_by_id.get(&key) {
            let item = &mut self.tasks[idx];
            if item.status == DownloadTaskStatus::Downloading && !item.is_tampered() {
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
        self.apply_progress_with(payload, false, |_| meta);
    }

    pub(crate) fn apply_progress_with(
        &mut self,
        payload: &DownloadProgressPayload,
        covered: bool,
        meta_for: impl FnOnce(&str) -> DownloadTaskMeta,
    ) -> Option<(String, bool)> {
        let key = canonical_lookup_id(&payload.task_id);
        if key.is_empty() {
            return None;
        }
        let previous = self.index_by_id.get(&key);
        if previous.and_then(|&idx| self.tasks[idx].attempt_id) != payload.attempt_id {
            return None;
        }
        let mut list_changed = previous.is_none();
        let idx = match previous {
            Some(&idx) => idx,
            None if covered => return None,
            None => {
                self.begin_task(
                    &payload.task_id,
                    DownloadTaskMode::Install,
                    None,
                    None,
                    meta_for(&key),
                );
                self.index_by_id[&key]
            }
        };
        let item = &mut self.tasks[idx];

        if item.last_core_state == Some(DownloadState::Tampered)
            || (item.attempt_id.is_some()
                && item
                    .last_core_state
                    .is_some_and(|state| state.is_completed())
                && payload.state == DownloadState::Error)
        {
            return None;
        }
        let late_transfer = item.attempt_id.is_some()
            && matches!(
                payload.state,
                DownloadState::Downloading | DownloadState::Verifying
            )
            && (item.status == DownloadTaskStatus::Installing
                || (item.last_core_state != Some(DownloadState::Error)
                    && payload.downloaded_bytes < item.downloaded_bytes)
                || (payload.state == DownloadState::Downloading
                    && item.total_bytes > 0
                    && item.last_core_state == Some(DownloadState::Verifying))
                || item.last_core_state.is_some_and(|s| s.is_completed()));
        if covered
            || item.command_finished
            || late_transfer
            || (item.attempt_id.is_some()
                && item.status == DownloadTaskStatus::Installing
                && payload.state.is_completed())
        {
            return item
                .merge_late_metadata(payload)
                .map(|list_changed| (key, list_changed));
        }
        let status = item.status;
        if let Some(ref name) = payload.file_name {
            if !name.is_empty() && *name != item.asset_name {
                list_changed = true;
                item.asset_name.clone_from(name);
            }
        }
        item.last_core_state = Some(payload.state);

        // Direct transfer errors can be followed by a mirror attempt. Do
        // not enable retry/dismiss before the owning command has settled.
        if item.attempt_id.is_some() && payload.state.is_terminal() {
            if payload.state == DownloadState::Tampered {
                item.is_cancelling = false;
                item.message.clone_from(&payload.message);
            }
            if payload.state.is_completed() {
                item.verified = Some(payload.state == DownloadState::Verified);
                item.downloaded_bytes = payload.downloaded_bytes;
                item.total_bytes = payload.total_bytes;
            }
            item.speed_bytes_per_sec = 0;
            return Some((key, list_changed));
        }
        let user_cancelled = item.status == DownloadTaskStatus::Cancelled;
        match payload.state {
            // 用户取消后迟到的进度帧不得把任务复活为活跃态。
            DownloadState::Downloading
            | DownloadState::Verifying
            | DownloadState::Installing
            | DownloadState::Error
            | DownloadState::Tampered
                if user_cancelled => {}
            DownloadState::Downloading | DownloadState::Verifying => {
                item.status = DownloadTaskStatus::Downloading;
                item.downloaded_bytes = payload.downloaded_bytes;
                item.total_bytes = payload.total_bytes;
                item.speed_bytes_per_sec = payload.speed_bytes_per_sec;
                if payload.message.is_some() {
                    item.message = payload.message.clone();
                }
            }
            DownloadState::Installing => {
                item.status = DownloadTaskStatus::Installing;
                if payload.total_bytes > 0 {
                    item.downloaded_bytes = payload.downloaded_bytes;
                    item.total_bytes = payload.total_bytes;
                }
                item.is_cancelling = false;
                item.speed_bytes_per_sec = 0;
                item.message = payload.message.clone();
            }
            DownloadState::Cancelled => {
                item.status = DownloadTaskStatus::Cancelled;
                item.is_cancelling = false;
                item.speed_bytes_per_sec = 0;
                item.message = payload.message.clone();
                item.finished_at_ms = Some(now_millis());
            }
            DownloadState::InstallNeedsVerification | DownloadState::RestartRequired => {
                item.status = DownloadTaskStatus::Pending;
                item.is_cancelling = false;
                item.speed_bytes_per_sec = 0;
                item.message = None;
                item.finished_at_ms = Some(now_millis());
            }
            DownloadState::Error | DownloadState::Tampered => {
                item.status = DownloadTaskStatus::Error;
                item.is_cancelling = false;
                item.speed_bytes_per_sec = 0;
                item.message = payload.message.clone();
                item.finished_at_ms = Some(now_millis());
            }
            // verified / completed_unverified：记录校验结论；若尚在途则保留进度直至收尾或 resync 接管。
            DownloadState::Verified | DownloadState::CompletedUnverified => {
                item.verified = Some(payload.state == DownloadState::Verified);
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
        }
        Some((key, list_changed || status != item.status))
    }

    pub(crate) fn apply_confirmed_installs(&mut self, snapshot: &[DownloadTask]) {
        for proof in snapshot {
            if proof.install_reconciled
                && proof.state.is_completed()
                && proof.attempt_id.is_some()
                && self.get(&proof.task_id).is_some_and(|t| {
                    t.status == DownloadTaskStatus::Pending && t.attempt_id == proof.attempt_id
                })
            {
                self.mark_install_succeeded(&proof.task_id);
            }
        }
    }

    /// 收到 `RecvError::Lagged` 后按 `RuntimeSnapshot::downloads` 重建任务列表，保留全部在途与终态任务。
    pub fn apply_resync_snapshot(
        &mut self,
        snapshot_tasks: &[DownloadTask],
        meta_for: impl Fn(&str) -> DownloadTaskMeta,
    ) {
        self.apply_confirmed_installs(snapshot_tasks);
        for task in snapshot_tasks {
            let key = canonical_lookup_id(&task.task_id);
            if key.is_empty() {
                continue;
            }
            if self.get(&key).and_then(|item| item.attempt_id) != task.attempt_id {
                continue;
            }
            if task.attempt_id.is_some() {
                self.apply_progress_with(task, false, |_| unreachable!());
                continue;
            }
            let existing = match self.index_by_id.get(&key) {
                Some(&idx) if self.tasks[idx].command_finished => {
                    self.tasks[idx].merge_late_metadata(task);
                    continue;
                }
                Some(&idx) => Some(&self.tasks[idx]),
                None => None,
            };
            let meta = if existing.is_some_and(|item| {
                !item.app_name.is_empty() && item.icon.is_some() && item.icon_bg.is_some()
            }) {
                DownloadTaskMeta::default()
            } else {
                meta_for(&key)
            };
            let now = now_millis();

            let finished_at = (task.updated_at.max(0) as u64)
                .saturating_mul(1000)
                .max(now);
            let (status, verified, finished_at_ms) = match task.state {
                DownloadState::Downloading | DownloadState::Verifying => {
                    (DownloadTaskStatus::Downloading, None, None)
                }
                DownloadState::Installing => (DownloadTaskStatus::Installing, None, None),
                DownloadState::Verified => {
                    (DownloadTaskStatus::Completed, Some(true), Some(finished_at))
                }
                DownloadState::CompletedUnverified => (
                    DownloadTaskStatus::Completed,
                    Some(false),
                    Some(finished_at),
                ),
                DownloadState::InstallNeedsVerification | DownloadState::RestartRequired => {
                    (DownloadTaskStatus::Pending, None, Some(finished_at))
                }
                DownloadState::Cancelled => {
                    (DownloadTaskStatus::Cancelled, None, Some(finished_at))
                }
                DownloadState::Error | DownloadState::Tampered => {
                    (DownloadTaskStatus::Error, None, Some(finished_at))
                }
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
                requested_asset: existing.as_ref().and_then(|e| e.requested_asset.clone()),
                quick_install: existing.as_ref().is_some_and(|t| t.quick_install),
                release_target: existing.as_ref().and_then(|e| e.release_target.clone()),
                expected_version: existing.as_ref().and_then(|e| e.expected_version.clone()),
                expected_install_dir: existing
                    .as_ref()
                    .and_then(|e| e.expected_install_dir.clone()),
                observed_package_choice: None,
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
                package_failure: existing.as_ref().and_then(|e| e.package_failure.clone()),
                cancellation_stage: existing.as_ref().and_then(|e| e.cancellation_stage),
                is_cancelling: false,
                placement: existing.as_ref().map(|e| e.placement).unwrap_or_default(),
                custom_install_dir: existing.as_ref().and_then(|e| e.custom_install_dir.clone()),
                file_path: existing.as_ref().and_then(|e| e.file_path.clone()),
                source_token: existing.as_ref().and_then(|e| e.source_token.clone()),
                sha256: existing.as_ref().and_then(|e| e.sha256.clone()),
                verified: verified.or_else(|| existing.as_ref().and_then(|e| e.verified)),
                last_core_state: Some(task.state),
                started_at_ms: existing
                    .as_ref()
                    .map(|e| e.started_at_ms)
                    .unwrap_or((task.updated_at.max(0) as u64).saturating_mul(1000)),
                finished_at_ms,
                command_finished: false,
                attempt_id: task.attempt_id,
            };
            self.upsert(key, item);
        }
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    fn progress(id: &str, state: DownloadState) -> DownloadProgressPayload {
        DownloadProgressPayload {
            attempt_id: None,
            task_id: id.to_string(),
            downloaded_bytes: 10,
            total_bytes: 100,
            speed_bytes_per_sec: 5,
            state,
            message: Some("core failure".to_string()),
            file_name: None,
        }
    }

    fn begin(ds: &mut DownloadStore, id: &str, mode: DownloadTaskMode) {
        ds.begin_task(id, mode, Some("app.zip"), None, DownloadTaskMeta::default());
    }

    #[test]
    fn transfer_progress_tracks_bytes_and_ignores_late_frames_after_failure() {
        let mut ds = DownloadStore::new();
        let id = "acme/tool";
        begin(&mut ds, id, DownloadTaskMode::Install);
        let fraction = |ds: &DownloadStore| ds.get(id).unwrap().transfer_fraction();
        assert_eq!(fraction(&ds), Some(0.0));
        let mut p = progress(id, DownloadState::Downloading);
        p.total_bytes = 0;
        ds.apply_progress(&p, DownloadTaskMeta::default());
        assert_eq!(fraction(&ds), Some(0.0));
        assert_eq!(ds.get(id).unwrap().accessible_transfer_percent(), None);
        p.total_bytes = 40;
        ds.apply_progress(&p, DownloadTaskMeta::default());
        assert_eq!(fraction(&ds), Some(0.25));
        assert_eq!(
            ds.get(id).unwrap().accessible_transfer_percent(),
            Some(25.0)
        );
        p.state = DownloadState::Installing;
        p.total_bytes = 0;
        ds.apply_progress(&p, DownloadTaskMeta::default());
        assert_eq!(fraction(&ds), Some(1.0));
        assert_eq!(
            ds.get(id).unwrap().accessible_transfer_percent(),
            Some(100.0)
        );
        ds.mark_error(id, "setup failed");
        ds.apply_progress(&p, DownloadTaskMeta::default());
        assert_eq!(fraction(&ds), None);
        assert_eq!(ds.get(id).unwrap().message.as_deref(), Some("setup failed"));
    }

    #[test]
    fn card_and_featured_status_share_an_actual_byte_phase_and_inspect_terminal_failure() {
        use crate::components::{resolve_install_action, InstallActionKind, InstallStatus};
        #[derive(serde::Deserialize)]
        struct Case {
            state: DownloadState,
            bytes: u64,
            total: u64,
            label: String,
            action: String,
        }
        let cases: Vec<Case> = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/card_task_phases.json"
        ))
        .unwrap();
        for c in cases {
            let mut ds = DownloadStore::new();
            let id = "octo/hero";
            let at = ds.begin_command(
                id,
                DownloadTaskMode::Install,
                None,
                None,
                Default::default(),
                Default::default(),
            );
            let mut frame = progress(id, c.state);
            frame.attempt_id = Some(at);
            frame.downloaded_bytes = c.bytes;
            frame.total_bytes = c.total;
            ds.apply_progress(&frame, Default::default());
            match c.state {
                DownloadState::Error => {
                    ds.mark_error(id, "setup failed");
                }
                DownloadState::RestartRequired | DownloadState::InstallNeedsVerification => {
                    ds.mark_pending(id, c.state == DownloadState::RestartRequired);
                }
                _ => {}
            }
            let task = ds.get(id).unwrap();
            let mut status = InstallStatus::new(false, Some(false), task.status.is_active())
                .progress_pct(task.transfer_percent());
            status.task_phase = task.card_phase();
            assert_eq!(
                status.task_label(crate::i18n::Locale::EnUs).as_deref(),
                Some(c.label.as_str()),
                "{:?}",
                c.state
            );
            assert_eq!(
                resolve_install_action(&[], status),
                if c.action == "detail" {
                    InstallActionKind::Detail
                } else {
                    InstallActionKind::Installing
                }
            );
        }
    }

    #[test]
    fn completed_install_receipts_are_hidden_but_downloads_stay_visible() {
        let mut ds = DownloadStore::new();
        for mode in [
            DownloadTaskMode::Update,
            DownloadTaskMode::Install,
            DownloadTaskMode::DownloadOnly,
        ] {
            let id = "acme/tool";
            ds.begin_command(id, mode, None, None, Default::default(), Default::default());
            assert!(ds.get(id).unwrap().visible_in_downloads());
            ds.mark_install_succeeded(id);
            assert_eq!(
                ds.get(id).unwrap().visible_in_downloads(),
                mode == DownloadTaskMode::DownloadOnly
            );
        }
    }

    #[test]
    fn cache_check_and_late_events_never_show_a_false_percentage() {
        let mut ds = DownloadStore::new();
        let id = "acme/tool";
        let attempt = ds.begin_command(
            id,
            DownloadTaskMode::Install,
            None,
            None,
            Default::default(),
            DownloadTaskMeta::default(),
        );
        let mut p = progress(id, DownloadState::Verifying);
        p.attempt_id = Some(attempt);
        p.downloaded_bytes = 0;
        p.total_bytes = 0;
        ds.apply_progress(&p, DownloadTaskMeta::default());
        assert_eq!(ds.get(id).unwrap().transfer_fraction(), Some(0.0));
        assert_eq!(ds.get(id).unwrap().transfer_percent(), None);
        p.state = DownloadState::Downloading;
        p.total_bytes = 40;
        for bytes in [10, 5] {
            p.downloaded_bytes = bytes;
            ds.apply_progress(&p, DownloadTaskMeta::default());
            assert_eq!(ds.get(id).unwrap().transfer_percent(), Some(25));
        }
        p.downloaded_bytes = 40;
        for state in [
            DownloadState::Verifying,
            DownloadState::Installing,
            DownloadState::Downloading,
        ] {
            p.state = state;
            ds.apply_progress(&p, DownloadTaskMeta::default());
            assert_eq!(ds.get(id).unwrap().transfer_percent(), None);
        }
        assert_eq!(ds.get(id).unwrap().status, DownloadTaskStatus::Installing);
        p.attempt_id = Some(ds.begin_command(
            id,
            DownloadTaskMode::Install,
            None,
            None,
            Default::default(),
            DownloadTaskMeta::default(),
        ));
        p.state = DownloadState::Tampered;
        ds.apply_progress(&p, DownloadTaskMeta::default());
        let task = ds.get(id).unwrap();
        assert!(task.is_tampered() && task.status.is_active());
        assert_eq!(task.transfer_fraction(), None);
        assert_eq!(task.transfer_percent(), None);
    }

    #[test]
    fn command_receipt_owns_completion_across_verification_resync_and_retry() {
        let mut ds = DownloadStore::new();
        let id = "acme/tool";
        let begin = |ds: &mut DownloadStore| {
            ds.begin_command(
                id,
                DownloadTaskMode::Install,
                None,
                None,
                Default::default(),
                DownloadTaskMeta::default(),
            )
        };
        let first = begin(&mut ds);
        let mut p = progress(id, DownloadState::Verifying);
        p.attempt_id = Some(first);
        p.downloaded_bytes = p.total_bytes;
        ds.apply_progress(&p, DownloadTaskMeta::default());
        assert_eq!(ds.active_count(), 1);
        p.state = DownloadState::Verified;
        let snapshot = [DownloadTask::from_progress(p.clone(), 1)];
        ds.apply_resync_snapshot(&snapshot, |_| unreachable!());
        assert_eq!(ds.active_count(), 1);
        for state in [DownloadState::Error, DownloadState::Downloading] {
            let mut late = p.clone();
            late.state = state;
            late.downloaded_bytes = 1;
            ds.apply_progress(&late, DownloadTaskMeta::default());
        }
        assert_eq!(
            ds.get(id).unwrap().last_core_state,
            Some(DownloadState::Verified)
        );
        assert_eq!(
            ds.get(id).unwrap().accessible_transfer_percent(),
            Some(100.0)
        );
        p.state = DownloadState::Installing;
        ds.apply_progress(&p, DownloadTaskMeta::default());
        assert_eq!(ds.get(id).unwrap().status, DownloadTaskStatus::Installing);
        ds.mark_error(id, "setup failed");
        assert_eq!(ds.get(id).unwrap().status, DownloadTaskStatus::Error);
        let second = begin(&mut ds);
        ds.apply_progress(&p, DownloadTaskMeta::default());
        ds.apply_resync_snapshot(&snapshot, |_| unreachable!());
        assert_eq!(ds.get(id).unwrap().status, DownloadTaskStatus::Downloading);
        assert_eq!(ds.get(id).unwrap().verified, None);
        assert_ne!(first, second);
        ds.mark_cancelled(id);
        ds.dismiss_task(id);
        p.attempt_id = Some(second);
        ds.apply_progress(&p, DownloadTaskMeta::default());
        assert!(ds.get(id).is_none());
    }

    #[test]
    fn late_inventory_requires_committed_evidence_for_the_exact_pending_attempt() {
        for reboot in [false, true] {
            let mut ds = DownloadStore::new();
            let id = "acme/tool";
            let attempt = ds.begin_command(
                id,
                DownloadTaskMode::Update,
                None,
                None,
                Default::default(),
                Default::default(),
            );
            ds.mark_pending(id, reboot);
            let mut frame = progress(id, DownloadState::Verified);
            frame.attempt_id = Some(attempt);
            let mut proof = DownloadTask::from_progress(frame, 1);
            ds.apply_confirmed_installs(std::slice::from_ref(&proof));
            assert_eq!(ds.get(id).unwrap().status, DownloadTaskStatus::Pending);
            proof.install_reconciled = true;
            proof.attempt_id = Some(attempt.wrapping_sub(1));
            ds.apply_confirmed_installs(std::slice::from_ref(&proof));
            assert_eq!(ds.get(id).unwrap().status, DownloadTaskStatus::Pending);
            proof.attempt_id = Some(attempt);
            ds.apply_resync_snapshot(&[proof], |_| unreachable!());
            assert!(!ds.get(id).unwrap().visible_in_downloads());
        }
    }

    #[test]
    fn typed_mismatch_receipt_needs_no_terminal_progress_frame() {
        for mode in [DownloadTaskMode::Install, DownloadTaskMode::DownloadOnly] {
            let mut store = DownloadStore::new();
            let id = "acme/tool";
            let attempt = store.begin_command(
                id,
                mode,
                None,
                None,
                Default::default(),
                DownloadTaskMeta::default(),
            );
            store.set_cancelling(id, true);
            let mismatch = yezi_core::AppError::IntegrityMismatch("digest differs".into());
            assert_eq!(
                store.mark_command_error(id, &mismatch),
                TaskFailureOutcome::Error
            );
            let mut late = progress(id, DownloadState::Cancelled);
            late.attempt_id = Some(attempt);
            store.apply_progress(&late, DownloadTaskMeta::default());
            let task = store.get(id).unwrap();
            assert!(task.is_tampered());
            assert_eq!(task.status, DownloadTaskStatus::Error);
            assert_eq!(task.message.as_deref(), Some("digest differs"));
        }
    }

    #[test]
    fn tampered_download_keeps_security_message_across_cancel_and_receipt() {
        let id = "acme/tool";
        let mut ds = DownloadStore::new();
        for mode in [DownloadTaskMode::Install, DownloadTaskMode::DownloadOnly] {
            let attempt = ds.begin_command(
                id,
                mode,
                None,
                None,
                Default::default(),
                DownloadTaskMeta::default(),
            );
            ds.set_cancelling(id, true);
            let mut p = progress(id, DownloadState::Tampered);
            p.attempt_id = Some(attempt);
            p.message = Some("SHA-256 mismatch".into());
            ds.apply_progress(&p, DownloadTaskMeta::default());
            p.state = DownloadState::Cancelled;
            ds.apply_progress(&p, DownloadTaskMeta::default());
            assert_eq!(ds.active_count(), 1);
            ds.mark_error(id, "failed");
            let task = ds.get(id).unwrap();
            assert_eq!(task.status, DownloadTaskStatus::Error);
            assert_eq!(task.last_core_state, Some(DownloadState::Tampered));
            assert_eq!(task.message.as_deref(), Some("SHA-256 mismatch"));
            assert!(!task.is_cancelling);
        }
    }

    #[test]
    fn install_success_and_failure_release_active_state() {
        let mut ds = DownloadStore::new();
        begin(&mut ds, "acme/ok", DownloadTaskMode::Install);
        ds.apply_progress(
            &progress("acme/ok", DownloadState::Installing),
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
            &progress("acme/b", DownloadState::Cancelled),
            DownloadTaskMeta::default(),
        );
        assert!(ds.mark_error("acme/b", "aborted").is_user_cancel());
        ds.apply_progress(
            &progress("acme/b", DownloadState::Downloading),
            DownloadTaskMeta::default(),
        );
        ds.apply_progress(
            &progress("acme/b", DownloadState::Error),
            DownloadTaskMeta::default(),
        );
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
    fn late_frames_and_snapshots_cannot_reopen_finished_commands_but_retry_can() {
        let mut ds = DownloadStore::new();
        let id = "acme/a";
        begin(&mut ds, id, DownloadTaskMode::Install);
        ds.mark_error(id, "failed");
        let late = progress(id, DownloadState::Downloading);
        ds.apply_progress(&late, DownloadTaskMeta::default());
        ds.apply_resync_snapshot(
            &[DownloadTask::from_progress(late.clone(), 1)],
            |_| unreachable!(),
        );
        let task = ds.get(id).unwrap();
        assert_eq!(task.status, DownloadTaskStatus::Error);
        assert_eq!(task.message.as_deref(), Some("failed"));
        begin(&mut ds, id, DownloadTaskMode::Install);
        ds.apply_progress(&late, DownloadTaskMeta::default());
        let task = ds.get(id).unwrap();
        assert_eq!(task.status, DownloadTaskStatus::Downloading);
        assert_eq!(task.downloaded_bytes, 10);
    }

    #[test]
    fn snapshot_fills_missing_metadata_once_and_keeps_the_requested_asset() {
        let mut ds = DownloadStore::new();
        begin(&mut ds, "acme/a", DownloadTaskMode::Update);
        let snapshot = [DownloadTask::from_progress(
            progress("ACME/A", DownloadState::Verified),
            10,
        )];
        ds.apply_resync_snapshot(&snapshot, |id| {
            assert_eq!(id, "acme/a");
            DownloadTaskMeta {
                app_name: "A".into(),
                icon: Some("a.png".into()),
                icon_bg: Some("white".into()),
            }
        });
        ds.apply_resync_snapshot(&snapshot, |_| panic!("metadata is already complete"));
        let task = ds.get("acme/a").unwrap();
        assert_eq!(task.icon.as_deref(), Some("a.png"));
        assert_eq!(task.icon_bg.as_deref(), Some("white"));
        assert_eq!(task.mode, DownloadTaskMode::Update);
        assert_eq!(task.requested_asset.as_deref(), Some("app.zip"));
        assert_eq!(task.status, DownloadTaskStatus::Completed);
        assert_eq!(task.verified, Some(true));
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
