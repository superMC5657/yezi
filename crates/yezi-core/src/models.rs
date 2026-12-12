//! 核心领域 DTO 重导出（定义归口 `yezi-model`）及 `EventHub` 发送扩展。

pub use yezi_model::models::*;

/// 为 [`DownloadProgressPayload`] 提供向 [`crate::events::EventHub`] 发射的便捷扩展方法。
pub trait DownloadProgressEventExt {
    fn emit(&self, hub: &crate::events::EventHub);
}

impl DownloadProgressEventExt for DownloadProgressPayload {
    fn emit(&self, hub: &crate::events::EventHub) {
        hub.emit(crate::events::CoreEvent::DownloadProgress(self.clone()));
    }
}

/// 便捷发送单条状态变更进度事件。
pub fn emit_download_state(
    hub: &crate::events::EventHub,
    task_id: &str,
    state: DownloadState,
    message: Option<String>,
    file_name: Option<String>,
) {
    DownloadProgressPayload {
        task_id: task_id.to_string(),
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        state,
        message,
        file_name,
    }
    .emit(hub);
}
