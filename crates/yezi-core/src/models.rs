//! 核心领域 DTO 重导出（定义归口 `yezi-model`）及 `EventHub` 发送扩展（归口 `yezi-net::events`）。

pub use yezi_model::{homepage, installed_view, models::*, share};
pub use yezi_net::events::{emit_download_state, DownloadProgressEventExt};
