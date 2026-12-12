//! YeZi Layer 3 桌面端专属执行层（ADR-0037）：
//! 聚合下载安装引擎（`installer`）、客户端自更新（`self_update`）、桌面窗口尺寸计算（`window_size`）
//! 与桌面协议注册（`deeplink`）。本 Crate 仅桌面端引入，不进入未来移动端（iOS / Android）构建图。

pub mod autostart;
pub mod deeplink;
pub mod installer;
pub mod self_update;
pub mod window_size;

pub use autostart::{
    autostart_registry_value_name, sync_launch_on_startup, sync_launch_on_startup_for_channel,
};
pub use yezi_db::{AppError, AppErrorKind, AppResult};
