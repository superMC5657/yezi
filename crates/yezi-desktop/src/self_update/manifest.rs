use super::SelfUpdateError;
use reqwest::header::{ACCEPT, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use yezi_model::ReleaseChannel;
use yezi_net::forge::http::{
    manifest_client, read_body_capped, BodyReadError, JSON_ACCEPT_VALUE, USER_AGENT_VALUE,
};

/// 更新清单响应体上限（2 MiB）。
const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;

/// 远端 `latest*.json` 清单 Schema（兼容 Tauri updater 扩展字段）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub pub_date: Option<String>,
    #[serde(default)]
    pub platforms: HashMap<String, PlatformAsset>,
}

/// 单个目标平台更新包元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformAsset {
    pub url: String,
    pub signature: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
}

/// 发现可用客户端更新后的强类型摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingClientUpdate {
    pub version: String,
    pub current_version: String,
    pub notes: String,
    pub pub_date: Option<String>,
    pub url: String,
    pub signature: String,
    pub platform_key: String,
    pub endpoint_used: String,
    pub asset_name: Option<String>,
    pub size: Option<u64>,
}

/// 自更新目标平台分类（决定清单 `platforms` 查询键与安装交接策略）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPlatform {
    WindowsX8664,
    DarwinAarch64,
    DarwinX8664,
    LinuxX8664AppImage,
    LinuxX8664Deb,
}

impl TargetPlatform {
    /// 探测当前编译与运行环境对应的目标平台（Linux 存在非空 `APPIMAGE` 环境变量时走 AppImage）。
    pub fn detect() -> Result<Self, SelfUpdateError> {
        let has_appimage =
            std::env::var_os("APPIMAGE").is_some_and(|v| !v.to_string_lossy().trim().is_empty());
        Self::from_os_arch(std::env::consts::OS, std::env::consts::ARCH, has_appimage)
    }

    /// 按显式 `(os, arch, has_appimage)` 映射到目标平台（供跨平台单元测试直接覆盖）。
    pub fn from_os_arch(os: &str, arch: &str, has_appimage: bool) -> Result<Self, SelfUpdateError> {
        match (os, arch) {
            ("windows", "x86_64") => Ok(Self::WindowsX8664),
            ("macos", "aarch64") => Ok(Self::DarwinAarch64),
            ("macos", "x86_64") => Ok(Self::DarwinX8664),
            ("linux", "x86_64") => {
                if has_appimage {
                    Ok(Self::LinuxX8664AppImage)
                } else {
                    Ok(Self::LinuxX8664Deb)
                }
            }
            _ => Err(SelfUpdateError::UnsupportedPlatform(format!("{os}-{arch}"))),
        }
    }

    /// 返回清单 `platforms` 映射表中的候选查询键（按优先级排序）。
    pub fn manifest_keys(self) -> &'static [&'static str] {
        match self {
            Self::WindowsX8664 => &["windows-x86_64"],
            Self::DarwinAarch64 => &["darwin-aarch64"],
            Self::DarwinX8664 => &["darwin-x86_64"],
            Self::LinuxX8664AppImage => &["linux-x86_64-appimage", "linux-x86_64"],
            Self::LinuxX8664Deb => &["linux-x86_64-deb"],
        }
    }

    pub fn primary_key(self) -> &'static str {
        self.manifest_keys()[0]
    }
}

/// 当前客户端编译期 SemVer 版本号（来自 `CARGO_PKG_VERSION`）。
pub fn current_app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// 解析客户端版本号（允许前导 `v` / `V` 前缀与首尾空白）。
pub fn parse_semver(raw: &str) -> Result<semver::Version, SelfUpdateError> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    semver::Version::parse(stripped)
        .map_err(|e| SelfUpdateError::ManifestParse(format!("版本号 '{raw}' 无效: {e}")))
}

/// 判断远端版本是否严格高于当前版本。
pub fn is_newer_version(remote: &str, current: &str) -> Result<bool, SelfUpdateError> {
    let remote_ver = parse_semver(remote)?;
    let current_ver = parse_semver(current)?;
    Ok(remote_ver > current_ver)
}

/// 从清单中选择当前目标平台对应的更新包条目。
pub fn select_platform_asset(
    manifest: &UpdateManifest,
    target: TargetPlatform,
) -> Result<(&'static str, &PlatformAsset), SelfUpdateError> {
    for key in target.manifest_keys() {
        if let Some(asset) = manifest.platforms.get(*key) {
            return Ok((*key, asset));
        }
    }
    Err(SelfUpdateError::UnsupportedPlatform(
        target.primary_key().to_string(),
    ))
}

/// 按指定发布通道返回对应的更新清单端点列表。
pub fn endpoints_for_channel(channel: ReleaseChannel) -> Vec<String> {
    let cfg = yezi_net::config::get_project_config();
    cfg.updater.endpoints_for(channel).to_vec()
}

/// 按当前生效通道返回对应的更新清单端点列表。
pub fn endpoints_for_active_channel() -> Vec<String> {
    let app = yezi_net::config::active_process_app_config();
    endpoints_for_channel(app.channel)
}

/// 使用指定通道端点、`CARGO_PKG_VERSION` 与宿主平台检查客户端更新。
pub async fn check_for_update_for_channel(
    channel: ReleaseChannel,
) -> Result<Option<PendingClientUpdate>, SelfUpdateError> {
    let endpoints = endpoints_for_channel(channel);
    let target = TargetPlatform::detect()?;
    check_for_update_with(&endpoints, current_app_version(), target).await
}

/// 使用当前生效通道端点、`CARGO_PKG_VERSION` 与宿主平台检查客户端更新。
pub async fn check_for_update() -> Result<Option<PendingClientUpdate>, SelfUpdateError> {
    let app = yezi_net::config::active_process_app_config();
    check_for_update_for_channel(app.channel).await
}

/// 按给定端点顺序拉取更新清单，任一端点请求或解析失败时自动回退到下一个端点。
pub async fn check_for_update_with(
    endpoints: &[String],
    current_version: &str,
    target: TargetPlatform,
) -> Result<Option<PendingClientUpdate>, SelfUpdateError> {
    if endpoints.is_empty() {
        return Err(SelfUpdateError::InvalidConfig(
            "updater endpoints 列表为空".to_string(),
        ));
    }
    let current_ver = parse_semver(current_version)?;

    let mut last_error: Option<SelfUpdateError> = None;
    for endpoint in endpoints {
        let trimmed = endpoint.trim();
        if trimmed.is_empty() {
            continue;
        }
        match fetch_manifest_from_endpoint(trimmed).await {
            Ok(manifest) => {
                let remote_ver = match parse_semver(&manifest.version) {
                    Ok(v) => v,
                    Err(e) => {
                        log_endpoint_failure(trimmed, &e.to_string());
                        last_error = Some(e);
                        continue;
                    }
                };
                if remote_ver <= current_ver {
                    return Ok(None);
                }

                // 单端点缺少当前平台资产不代表其它端点也缺，继续尝试下一候选端点。
                let (platform_key, asset) = match select_platform_asset(&manifest, target) {
                    Ok(found) => found,
                    Err(e) => {
                        log_endpoint_failure(trimmed, &e.to_string());
                        last_error = Some(e);
                        continue;
                    }
                };
                if asset.url.trim().is_empty() || asset.signature.trim().is_empty() {
                    let err = SelfUpdateError::ManifestParse(format!(
                        "平台 '{platform_key}' 缺少 url 或 signature"
                    ));
                    log_endpoint_failure(trimmed, &err.to_string());
                    last_error = Some(err);
                    continue;
                }

                let asset_name = asset
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| extract_filename_from_url(&asset.url));

                return Ok(Some(PendingClientUpdate {
                    version: remote_ver.to_string(),
                    current_version: current_ver.to_string(),
                    notes: manifest.notes.clone().unwrap_or_default(),
                    pub_date: manifest.pub_date.clone(),
                    url: asset.url.trim().to_string(),
                    signature: asset.signature.trim().to_string(),
                    platform_key: platform_key.to_string(),
                    endpoint_used: trimmed.to_string(),
                    asset_name,
                    size: asset.size,
                }));
            }
            Err(err) => {
                log_endpoint_failure(trimmed, &err.to_string());
                last_error = Some(err);
            }
        }
    }

    Err(last_error
        .unwrap_or_else(|| SelfUpdateError::ManifestFetch("没有可用的更新清单端点".to_string())))
}

async fn fetch_manifest_from_endpoint(url: &str) -> Result<UpdateManifest, SelfUpdateError> {
    let client = manifest_client();
    let resp = client
        .get(url)
        .header(USER_AGENT, USER_AGENT_VALUE)
        .header(ACCEPT, JSON_ACCEPT_VALUE)
        .send()
        .await
        .map_err(|e| {
            yezi_net::proxy::note_transport_error(&e);
            SelfUpdateError::ManifestFetch(format!(
                "请求 {} 失败: {}",
                yezi_net::log_support::sanitize_url(url),
                yezi_net::log_support::short_reason(&e.to_string())
            ))
        })?;

    let status = resp.status();
    if !status.is_success() {
        return Err(SelfUpdateError::ManifestFetch(format!(
            "{} 返回状态码 {}",
            yezi_net::log_support::sanitize_url(url),
            status
        )));
    }

    let body = read_body_capped(resp, MAX_MANIFEST_BYTES)
        .await
        .map_err(|e| match e {
            BodyReadError::TooLarge => {
                SelfUpdateError::ManifestParse("更新清单体积超过 2 MiB 上限".to_string())
            }
            BodyReadError::Transport(err) => {
                SelfUpdateError::ManifestFetch(format!("读取更新清单失败: {err}"))
            }
        })?;

    serde_json::from_slice::<UpdateManifest>(&body)
        .map_err(|e| SelfUpdateError::ManifestParse(format!("JSON 解析失败: {e}")))
}

fn log_endpoint_failure(url: &str, reason: &str) {
    let mut ev = yezi_net::z_log::WideEvent::new("self_update", "manifest endpoint failed");
    ev.field("host", yezi_net::log_support::host_of(url))
        .field("reason", yezi_net::log_support::short_reason(reason))
        .dev_url("url", url);
    ev.warn();
}

fn extract_filename_from_url(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    parsed
        .path_segments()?
        .rfind(|s| !s.is_empty())
        .map(str::to_string)
}
