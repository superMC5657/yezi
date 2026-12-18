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
    Ok(remote_ver.cmp_precedence(&current_ver).is_gt())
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
    check_release_update(&endpoints, current_app_version(), target, Some(channel)).await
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
    check_release_update(endpoints, current_version, target, None).await
}

pub(super) async fn check_release_update(
    endpoints: &[String],
    current_version: &str,
    target: TargetPlatform,
    channel: Option<ReleaseChannel>,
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
            Ok(None) => return Ok(None),
            Ok(Some(manifest)) => {
                let remote_ver = match parse_semver(&manifest.version) {
                    Ok(v) => v,
                    Err(e) => {
                        log_endpoint_failure(trimmed, &e.to_string());
                        last_error = Some(e);
                        continue;
                    }
                };
                if !remote_ver.cmp_precedence(&current_ver).is_gt() {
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

                if let Some(channel) = channel {
                    if !matches_release_asset(&asset.url, &remote_ver, channel, target) {
                        let err = SelfUpdateError::ManifestParse(format!(
                            "平台 '{platform_key}' 的更新包不属于当前发布通道"
                        ));
                        log_endpoint_failure(trimmed, &err.to_string());
                        last_error = Some(err);
                        continue;
                    }
                }

                let asset_name = if channel.is_some() {
                    // The verified route also establishes the expected file kind.
                    // Do not let an unsigned display name change its local extension.
                    extract_filename_from_url(&asset.url)
                } else {
                    asset
                        .name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| extract_filename_from_url(&asset.url))
                };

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

pub(crate) fn direct_mirrored_asset_url(url: &str, channel: ReleaseChannel) -> Option<&str> {
    let cfg = yezi_net::config::get_project_config();
    let prefix = cfg
        .updater
        .endpoints_for(channel)
        .iter()
        .find_map(|endpoint| {
            let (mirror, _) = endpoint.split_once("https://github.com/")?;
            (!mirror.is_empty()).then_some(mirror)
        })?;
    let direct = url.trim().strip_prefix(prefix)?;
    direct.starts_with("https://github.com/").then_some(direct)
}

fn matches_release_asset(
    url: &str,
    version: &semver::Version,
    channel: ReleaseChannel,
    target: TargetPlatform,
) -> bool {
    let cfg = yezi_net::config::get_project_config();
    // Both publishers use the same artifact key. Bind selection to the
    // configured direct repository/tag or its exact configured mirror prefix.
    let direct = direct_mirrored_asset_url(url, channel).unwrap_or_else(|| url.trim());
    let Ok(url) = reqwest::Url::parse(direct) else {
        return false;
    };
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    let repo = cfg.site.app_repo.trim().trim_matches('/');
    let tag_prefix = match channel {
        ReleaseChannel::Stable => "v",
        ReleaseChannel::Preview => "gpui-v",
    };
    let release_prefix = format!("/{repo}/releases/download/{tag_prefix}{version}/");
    let Some(file) = url.path().strip_prefix(&release_prefix) else {
        return false;
    };
    file.as_bytes()
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._-+".contains(byte))
        && match target {
            TargetPlatform::WindowsX8664 => file.ends_with(".exe"),
            TargetPlatform::DarwinAarch64 | TargetPlatform::DarwinX8664 => {
                file.ends_with(".app.tar.gz")
            }
            TargetPlatform::LinuxX8664AppImage => file.ends_with(".AppImage"),
            TargetPlatform::LinuxX8664Deb => file.ends_with(".deb"),
        }
}

async fn fetch_manifest_from_endpoint(
    url: &str,
) -> Result<Option<UpdateManifest>, SelfUpdateError> {
    let client = manifest_client();
    let resp = client
        .get(url)
        .header(USER_AGENT, USER_AGENT_VALUE)
        .header(ACCEPT, JSON_ACCEPT_VALUE)
        .timeout(yezi_net::client_registry::api_request_timeout())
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
    if status == reqwest::StatusCode::NO_CONTENT {
        return Ok(None);
    }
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
        .map(Some)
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

#[cfg(test)]
mod release_tests {
    use super::*;
    use yezi_net::test_support::{serve, Reply};

    fn release_url(tag: &str, name: &str) -> String {
        let root = yezi_net::config::get_project_config()
            .site
            .app_repo
            .trim_matches('/');
        format!("https://github.com/{root}/releases/download/{tag}/{name}")
    }

    #[tokio::test]
    async fn failed_wrong_channel_mirror_uses_only_the_proper_channel_direct_manifest() {
        for (channel, right, wrong, endpoint) in [
            (
                ReleaseChannel::Stable,
                "v99.0.0",
                "gpui-v99.0.0",
                "latest.json",
            ),
            (
                ReleaseChannel::Preview,
                "gpui-v99.0.0",
                "v99.0.0",
                "latest-preview.json",
            ),
        ] {
            let body = |tag| {
                serde_json::json!({
                    "version":"99.0.0",
                    "platforms": {"linux-x86_64-deb": {
                        "url": release_url(tag, "YeZi_99.0.0_amd64.deb"),
                        "signature":"fixture",
                        "name":"unsigned.exe"
                    }}
                })
                .to_string()
            };
            let crossed = body(wrong);
            let selected = body(right);
            let mirror = serve(move |_| Reply::ok(crossed.clone())).await;
            let direct = serve(move |_| Reply::ok(selected.clone())).await;
            let urls = [
                format!("{}/mirror-{endpoint}", mirror.base),
                format!("{}/{}", direct.base, endpoint),
            ];
            assert!(matches!(
                check_release_update(
                    &urls[..1],
                    "0.3.0",
                    TargetPlatform::LinuxX8664Deb,
                    Some(channel)
                )
                .await,
                Err(SelfUpdateError::ManifestParse(_))
            ));
            let update =
                check_release_update(&urls, "0.3.0", TargetPlatform::LinuxX8664Deb, Some(channel))
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(update.endpoint_used, urls[1]);
            assert_eq!(update.url, release_url(right, "YeZi_99.0.0_amd64.deb"));
            assert_eq!(update.asset_name.as_deref(), Some("YeZi_99.0.0_amd64.deb"));
            assert_eq!(mirror.hits(), 2);
            assert_eq!(direct.hits(), 1);
        }
    }

    #[tokio::test]
    async fn no_content_and_metadata_only_are_not_updates() {
        let first = serve(|_| Reply::status("204 No Content")).await;
        let second = serve(|_| Reply::ok(br#"{"version":"99.0.0"}"#.as_slice())).await;
        assert!(check_for_update_with(
            &[first.base.clone(), second.base.clone()],
            "0.3.0",
            TargetPlatform::WindowsX8664
        )
        .await
        .unwrap()
        .is_none());
        assert_eq!(second.hits(), 0);
        assert!(!is_newer_version("v0.3.0+build.2", "0.3.0+build.1").unwrap());
        assert!(is_newer_version("0.3.0", "0.3.0-rc.1").unwrap());
    }
}

#[cfg(test)]
#[test]
fn release_accelerator_cannot_replace_the_direct_artifact_identity() {
    let cfg = yezi_net::config::get_project_config();
    let (prefix, _) = cfg.updater.endpoints_stable[0]
        .split_once("https://github.com/")
        .unwrap();
    let repo = &cfg.site.app_repo;
    let version = parse_semver("99.0.0").unwrap();
    let direct = format!("https://github.com/{repo}/releases/download/v99.0.0/YeZi.AppImage");
    let mirror = format!("{prefix}{direct}");
    assert_eq!(
        direct_mirrored_asset_url(&mirror, ReleaseChannel::Stable),
        Some(direct.as_str())
    );
    assert!(matches_release_asset(
        &mirror,
        &version,
        ReleaseChannel::Stable,
        TargetPlatform::LinuxX8664AppImage
    ));
    for bad in [
        format!(
            "{prefix}https://not-github.invalid/{repo}/releases/download/v99.0.0/YeZi.AppImage"
        ),
        format!("{direct}?unexpected=1"),
        direct.replace("/v99.0.0/", "/gpui-v99.0.0/"),
        direct.replace(".AppImage", ".deb"),
    ] {
        assert!(!matches_release_asset(
            &bad,
            &version,
            ReleaseChannel::Stable,
            TargetPlatform::LinuxX8664AppImage
        ));
    }
}
