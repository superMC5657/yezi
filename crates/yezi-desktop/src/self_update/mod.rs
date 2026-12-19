//! 纯 Rust 客户端自更新引擎：
//! 按 `[app].channel` 拉取 `latest*.json` 清单、校验 minisign 签名并执行三平台安装交接。

pub mod install;
pub mod manifest;
pub mod verify;

#[cfg(test)]
mod tests;

pub use install::{install_verified_update, relaunch_current_app, InstallOutcome};
pub use manifest::{
    check_for_update, check_for_update_for_channel, check_for_update_with, current_app_version,
    endpoints_for_active_channel, endpoints_for_channel, is_newer_version, parse_semver,
    select_platform_asset, PendingClientUpdate, PlatformAsset, TargetPlatform, UpdateManifest,
};
pub use verify::{
    decode_public_key, decode_signature, download_and_verify, download_and_verify_with_pubkey,
    download_release_artifact, self_update_cache_dir, verify_bytes, verify_file, verify_file_async,
    ClientUpdateProgress,
};

/// 客户端自更新统一错误类型。
#[derive(Debug, thiserror::Error)]
pub enum SelfUpdateError {
    #[error("自更新配置无效: {0}")]
    InvalidConfig(String),
    #[error("请求更新清单失败: {0}")]
    ManifestFetch(String),
    #[error("解析更新清单失败: {0}")]
    ManifestParse(String),
    #[error("当前平台 ({0}) 在更新清单中无可用安装包")]
    UnsupportedPlatform(String),
    #[error("下载更新包失败: {0}")]
    Download(String),
    #[error("已取消下载客户端更新")]
    Cancelled,
    #[error("更新包签名校验失败: {0}")]
    SignatureInvalid(String),
    #[error("安装客户端更新失败: {0}")]
    Install(String),
    #[error("文件系统操作失败: {0}")]
    Io(#[from] std::io::Error),
}

impl From<SelfUpdateError> for crate::AppError {
    fn from(err: SelfUpdateError) -> Self {
        match err {
            SelfUpdateError::Cancelled => crate::AppError::Cancelled(err.to_string()),
            SelfUpdateError::Io(io_err) => crate::AppError::from(io_err),
            other => crate::AppError::Message(other.to_string()),
        }
    }
}

/// 返回配置中主仓库的 GitHub Releases 降级页地址（供检查/下载失败时展示手动下载入口）。
pub fn fallback_releases_url() -> String {
    fallback_releases_url_for_channel(yezi_net::config::active_process_app_config().channel)
}

pub fn fallback_releases_url_for_channel(channel: yezi_model::ReleaseChannel) -> String {
    let repo = yezi_net::config::get_project_config()
        .site
        .app_repo
        .trim()
        .trim_matches('/');
    let suffix = match channel {
        yezi_model::ReleaseChannel::Stable => "latest",
        yezi_model::ReleaseChannel::Preview => "",
    };
    if suffix.is_empty() {
        return format!("https://github.com/{repo}/releases");
    }
    format!("https://github.com/{repo}/releases/{suffix}")
}
