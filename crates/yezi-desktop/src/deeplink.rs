//! 深链协议重导出（纯解析/构建归口 `yezi-model::deeplink`）及桌面端协议注册。

pub use yezi_model::deeplink::*;
use yezi_model::ReleaseChannel;

#[cfg(any(windows, test))]
mod registration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolAction {
    Register,
    Uninstall,
}

/// 启动和安装共用同一套关联规则。调试进程不向系统发布临时构建路径。
pub fn sync_windows_protocol(
    channel: ReleaseChannel,
    action: ProtocolAction,
) -> Result<bool, String> {
    #[cfg(windows)]
    {
        if cfg!(any(debug_assertions, test)) {
            return Ok(false);
        }
        registration::windows::sync(channel, action).map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (channel, action);
        Ok(false)
    }
}
