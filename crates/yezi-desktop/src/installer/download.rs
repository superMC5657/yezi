use super::downloader_http::DownloadFailure;
use super::plan::{select_asset_for_plan, InstalledLayout};
use super::InstallMode;
use super::InstallerHost;
use crate::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use yezi_assets::TargetHost;
use yezi_model::models::{
    AppDetail, DownloadProgressPayload, DownloadState, ReleaseAsset, ReleaseStatus, ReleaseTarget,
};
use yezi_net::events::{DownloadProgressEventExt, EventHub};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadAssetResult {
    pub file_path: std::path::PathBuf,
    pub file_name: String,
    pub dir: std::path::PathBuf,
    pub sha256: String,
    pub verified: bool,
    /// Opaque release identity; never serialize the source URL or any credentials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_token: Option<String>,
}

/// Both shells compare the same public release generation. An unversioned or
/// unstamped source is insufficient evidence to attach an unsigned receipt.
pub fn source_token(tag: &str, asset: &ReleaseAsset) -> Option<String> {
    use sha2::{Digest, Sha256};
    let id = asset.upstream_id.as_deref()?;
    if tag.is_empty()
        || id.parse::<u64>().ok().filter(|id| *id > 0).is_none()
        || asset.download_url.is_empty()
    {
        return None;
    }
    let identity = serde_json::to_vec(&(
        tag,
        id,
        &asset.name,
        &asset.download_url,
        asset.size_bytes.to_string(),
        asset
            .sha256
            .as_deref()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase(),
    ))
    .ok()?;
    Some(format!("{:x}", Sha256::digest(identity)))
}

/// 无官方 SHA-256 校验清单时的安装门禁：默认拒绝并返回 [`AppError::UnverifiedChecksum`]，
/// 仅在用户显式确认（`allow_unverified == true`）后放行。
pub fn check_unverified_asset_gate(
    app_id: &str,
    asset: &ReleaseAsset,
    allow_unverified: bool,
) -> AppResult<()> {
    let has_checksum = asset
        .sha256
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_checksum && !allow_unverified {
        return Err(AppError::unverified_checksum(app_id, &asset.name));
    }
    Ok(())
}

fn download_dir_setting(state: &dyn InstallerHost) -> Option<String> {
    let raw = state
        .db()
        .ok()?
        .get_setting("download_dir")
        .ok()
        .flatten()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(super) async fn resolve_download_dir_async(
    state: &dyn InstallerHost,
) -> AppResult<Option<std::path::PathBuf>> {
    let Some(setting) = download_dir_setting(state) else {
        return Ok(None);
    };
    super::run_blocking(move || Some(super::paths::expand_env_path(&setting))).await
}

pub(crate) fn into_app_error(err: DownloadFailure) -> AppError {
    match err {
        DownloadFailure::Cancelled(msg) => AppError::cancelled(msg),
        DownloadFailure::Failed(msg) => AppError::new(msg),
        DownloadFailure::Tampered(msg) => AppError::IntegrityMismatch(msg),
    }
}

fn apply_late_cancel<T>(res: &Result<T, DownloadFailure>, cancelled: bool) -> bool {
    cancelled && res.is_ok()
}

/// One cancel handle from release lookup through the transfer handoff.
pub(super) struct DownloadSession<'a> {
    hub: Option<&'a EventHub>,
    state: &'a dyn InstallerHost,
    app_id: &'a str,
    guard: super::downloader_http::DownloadGuard<'a>,
    rx: tokio::sync::watch::Receiver<bool>,
}

impl<'a> DownloadSession<'a> {
    pub(super) fn begin(
        hub: Option<&'a EventHub>,
        state: &'a dyn InstallerHost,
        app_id: &'a str,
    ) -> Self {
        let (guard, rx) = state.downloads().register(app_id);
        Self {
            hub,
            state,
            app_id,
            guard,
            rx,
        }
    }

    pub(super) async fn prepare<T, E: Into<AppError>>(
        &mut self,
        select: impl std::future::Future<Output = Result<T, E>>,
    ) -> AppResult<T> {
        tokio::select! {
            biased;
            _ = super::downloader_progress::wait_cancelled(Some(&mut self.rx)) => {
                let payload = DownloadProgressPayload {
                    attempt_id: super::downloader_http::attempt_id(),
                    task_id: self.app_id.to_owned(),
                    downloaded_bytes: 0, total_bytes: 0, speed_bytes_per_sec: 0,
                    state: DownloadState::Cancelled, message: None, file_name: None,
                };
                self.state.downloads().record_progress(&payload);
                if let Some(hub) = self.hub { payload.emit(hub); }
                Err(AppError::cancelled(format!("{} 下载已取消", super::DOWNLOAD_CANCELLED_MARKER)))
            }
            result = select => result.map_err(Into::into),
        }
    }

    pub(super) async fn transfer(
        self,
        asset: &ReleaseAsset,
        custom_download_dir: Option<&std::path::Path>,
        install_after_download: bool,
    ) -> Result<(std::path::PathBuf, String), DownloadFailure> {
        let Self {
            hub,
            state,
            app_id,
            guard,
            rx: cancel_rx,
        } = self;
        let resolved = {
            let mirror = state.mirror().lock().map_err(|e| e.to_string())?;
            mirror.rewrite_installer_asset_url_resolved(&asset.download_url)
        };

        let res = super::downloader_http::download_with_event_hub(
            hub,
            Some(state.downloads()),
            super::downloader_http::DownloadRequest {
                task_id: app_id,
                download_url: &resolved.url,
                bypass_proxy_hosts: &resolved.bypass_hosts(),
                asset_name: &asset.name,
                expected_sha256: asset.sha256.as_deref(),
                custom_download_dir,
            },
            Some(cancel_rx.clone()),
            install_after_download,
        )
        .await;
        // Close the cancel window before checking its final value. This also
        // covers a cache hit or cancellation during the final flush/rename.
        drop(guard);
        if apply_late_cancel(&res, *cancel_rx.borrow()) {
            let payload = DownloadProgressPayload {
                attempt_id: super::downloader_http::attempt_id(),
                task_id: app_id.to_string(),
                downloaded_bytes: 0,
                total_bytes: 0,
                speed_bytes_per_sec: 0,
                state: DownloadState::Cancelled,
                message: None,
                file_name: Some(asset.name.clone()),
            };
            state.downloads().record_progress(&payload);
            if let Some(hub) = hub {
                payload.emit(hub);
            }
            return Err(DownloadFailure::Cancelled(format!(
                "{} 下载已取消",
                super::DOWNLOAD_CANCELLED_MARKER
            )));
        }
        res
    }
}

pub(crate) struct PreparedDownload {
    pub asset: ReleaseAsset,
    pub dest_path: std::path::PathBuf,
    pub actual_sha256: String,
    pub source_token: Option<String>,
}

pub fn release_changed(error: &AppError) -> bool {
    matches!(error, AppError::ReleaseChanged)
}

fn matches_digest(target: &ReleaseTarget, asset: &ReleaseAsset) -> bool {
    target.digests.get(&asset.name).is_none_or(|known| {
        asset
            .sha256
            .as_deref()
            .is_some_and(|actual| known.eq_ignore_ascii_case(actual))
    })
}

fn matches_target(detail: &AppDetail, expected: &ReleaseTarget) -> bool {
    detail.release.as_ref().is_some_and(|record| {
        detail.core.id.eq_ignore_ascii_case(&expected.app_id)
            && record.repo.eq_ignore_ascii_case(&expected.repo)
            && record.id.as_ref() == Some(&expected.id)
            && expected.tag == detail.core.latest_version
            && record.status == ReleaseStatus::Available
            && detail.is_stale != Some(true)
            && (expected.assets.is_some()
                || expected
                    .candidates
                    .as_ref()
                    .is_some_and(|ids| !ids.is_empty() && *ids == record.asset_ids))
    })
}

pub(super) fn verify_release_target(
    state: &dyn InstallerHost,
    detail: &AppDetail,
    asset: &ReleaseAsset,
    expected: Option<&ReleaseTarget>,
) -> AppResult<()> {
    let Some(record) = &detail.release else {
        return if expected.is_none() {
            Ok(())
        } else {
            Err(AppError::ReleaseChanged)
        };
    };
    let id = &detail.core.id;
    let current = state.db()?.release_source(id)?;
    if !current.eq_ignore_ascii_case(&record.repo) {
        return Err(AppError::ReleaseChanged);
    }
    if let Some(expected) = expected {
        if !matches_target(detail, expected) || !matches_digest(expected, asset) {
            return Err(AppError::ReleaseChanged);
        }
        if let Some(tokens) = &expected.assets {
            let token = source_token(&expected.tag, asset).ok_or(AppError::ReleaseChanged)?;
            if tokens.get(&asset.name) != Some(&token) {
                return Err(AppError::ReleaseChanged);
            }
        } else if !expected
            .candidates
            .as_ref()
            .is_some_and(|ids| ids.contains_key(&asset.name))
        {
            return Err(AppError::ReleaseChanged);
        }
    }
    Ok(())
}

pub async fn fetch_detail_for_install(
    state: &dyn InstallerHost,
    clean_id: &str,
    explicit_asset_name: Option<&str>,
) -> Result<AppDetail, String> {
    fetch_bound_detail(state, clean_id, explicit_asset_name, None, false)
        .await
        .map_err(|e| e.to_string())
}

async fn fetch_bound_detail(
    state: &dyn InstallerHost,
    clean_id: &str,
    explicit_asset_name: Option<&str>,
    expected: Option<&ReleaseTarget>,
    quick_install: bool,
) -> AppResult<AppDetail> {
    // Quick install has no prior detail selection. Pin the source before resolving latest.
    let quick_source = if quick_install && expected.is_none() && explicit_asset_name.is_none() {
        Some(
            state
                .db()?
                .release_source(clean_id)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let detail = state
        .resolve_detail(
            clean_id,
            expected.is_some() || explicit_asset_name.is_none(),
        )
        .await?;
    if detail.release.is_none()
        && detail.is_stale == Some(true)
        && detail.core.forge.as_deref() == Some("github")
    {
        return Err(AppError::ReleaseChanged);
    }
    if let Some(record) = &detail.release {
        if record.status == ReleaseStatus::Unavailable || detail.is_stale == Some(true) {
            return Err("暂时无法获取发布信息，请重试".into());
        }
        if record.status == ReleaseStatus::Empty {
            if expected.is_some() {
                return Err(AppError::ReleaseChanged);
            }
            return Err("暂无可用发布版本".into());
        }
        if let Some(source) = quick_source {
            if !record.repo.eq_ignore_ascii_case(&source) {
                return Err(AppError::ReleaseChanged);
            }
        } else if expected.is_none() && record.id.is_some() {
            return Err(AppError::ReleaseChanged);
        }
    }
    if let Some(target) = expected {
        if !matches_target(&detail, target)
            || !detail
                .releases
                .iter()
                .all(|asset| matches_digest(target, asset))
        {
            return Err(AppError::ReleaseChanged);
        }
        if let Some(tokens) = &target.assets {
            let selected = explicit_asset_name
                .or(target.default_asset.as_deref())
                .ok_or(AppError::ReleaseChanged)?;
            let asset = detail
                .releases
                .iter()
                .find(|asset| asset.name == selected)
                .ok_or(AppError::ReleaseChanged)?;
            let token = source_token(&target.tag, asset).ok_or(AppError::ReleaseChanged)?;
            if tokens.get(selected) != Some(&token) {
                return Err(AppError::ReleaseChanged);
            }
        } else if explicit_asset_name.is_some() {
            return Err(AppError::ReleaseChanged);
        }
    }
    Ok(detail)
}

/// Asset name recorded for apps imported by the scanner rather than installed from a release file.
const SYSTEM_DETECTED_ASSET: &str = "system_detected";

/// 获取详情并结合布局亲和度择取待下载资产。
pub async fn select_download_asset_with_plan(
    state: &dyn InstallerHost,
    clean_id: &str,
    mode: InstallMode,
    layout: &InstalledLayout,
    explicit_asset_name: Option<&str>,
    host: TargetHost,
) -> Result<(AppDetail, ReleaseAsset), String> {
    select_bound_asset_with_plan(
        state,
        clean_id,
        mode,
        layout,
        explicit_asset_name,
        host,
        None,
        false,
    )
    .await
    .map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn select_bound_asset_with_plan(
    state: &dyn InstallerHost,
    clean_id: &str,
    mode: InstallMode,
    layout: &InstalledLayout,
    explicit_asset_name: Option<&str>,
    host: TargetHost,
    expected: Option<&ReleaseTarget>,
    quick_install: bool,
) -> AppResult<(AppDetail, ReleaseAsset)> {
    if matches!(
        layout,
        InstalledLayout::SystemInstaller {
            kind_hint: Some(super::AssetKind::Rpm),
            ..
        }
    ) && !super::capabilities::for_host(state)
        .await
        .map_err(|e| e.to_string())?
        .permits_bound_rpm_update()
    {
        return Err(super::capabilities::RPM_SYSTEM_UPDATE.into());
    }
    let previous = if mode == InstallMode::Update {
        state
            .db()?
            .get_installed_app(clean_id)
            .map_err(|e| e.to_string())?
    } else {
        None
    };
    let detail = fetch_bound_detail(
        state,
        clean_id,
        explicit_asset_name,
        expected,
        quick_install && mode == InstallMode::Install,
    )
    .await?;
    // Do not acquire or download a payload that we know the host cannot install.
    // The download-only path deliberately does not call this planner.
    let environment = super::capabilities::for_host(state)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(requested) = explicit_asset_name {
        if let Some(a) = detail.releases.iter().find(|a| a.name == requested) {
            let availability = environment.actions(a, host).install;
            if availability == yezi_model::models::ActionAvailability::RequiresWindowsAppInstaller {
                return Err(super::capabilities::WINDOWS_APP_INSTALLER_REQUIRED.into());
            }
            if !availability.can_attempt() {
                return Err(format!(
                    "此构建无法在当前设备安装（{}）；仍可仅下载",
                    availability.code()
                )
                .into());
            }
        }
    }
    // Release display names can change without changing the installed Debian
    // package. Only an instance-bound receipt permits that fallback; archive
    // control name and architecture are still checked before system consent.
    #[cfg(target_os = "linux")]
    let deb = if matches!(
        layout,
        InstalledLayout::SystemInstaller {
            kind_hint: Some(super::AssetKind::Deb),
            ..
        }
    ) {
        if let Some(app) = &previous {
            let db = state.db()?;
            super::managed::receipt(&db, app)
                .map_err(|_| "无法核实原 deb 安装凭据，请重新选择安装包")?
                .as_deref()
                .map(super::deb::Identity::parse)
                .transpose()?
        } else {
            None
        }
    } else {
        None
    };
    // A scanned AppImage has no upstream asset name yet. Only the exact
    // update-bound external image can use the first release selection. The
    // freshly downloaded archive still must satisfy format/architecture and
    // original-file proof before any replacement; later updates use its real
    // recorded build line.
    #[cfg(target_os = "linux")]
    let bound_scanned_image = match (layout, previous.as_ref()) {
        (
            InstalledLayout::LinuxAppImage {
                file_path,
                is_yezi_managed: false,
            },
            Some(app),
        ) if host.os == yezi_assets::DetectedOs::Linux
            && app.install_method == "system_import"
            && app.install_scope == Some(super::InstallScope::ExternalInplace)
            && app.asset_name == SYSTEM_DETECTED_ASSET
            && app.asset_sha256 == "system_verified"
            && std::path::Path::new(&app.install_path) == file_path =>
        {
            let instance = state
                .db()?
                .installation(clean_id)
                .map_err(|e| e.to_string())?;
            instance.layout == "appimage"
                && instance.ownership == "external"
                && instance.file_proof.is_some()
        }
        _ => false,
    };
    let mut windows_family_filtered_kinds: Vec<String> = Vec::new();
    let eligible: Vec<_> = detail
        .releases
        .iter()
        .filter(|a| environment.actions(a, host).install.can_attempt())
        .filter(|a| {
            // An explicit selection must never fall back to another asset; automatic
            // updates stay on the same Windows registration family (MSIX vs Win32).
            if explicit_asset_name.is_some_and(|name| a.name != name) {
                return false;
            }
            if explicit_asset_name.is_none() {
                if let Some(app) = &previous {
                    if host.os == yezi_assets::DetectedOs::Windows
                        && super::appx_receipt::is_installed(app)
                            != super::capabilities::is_windows_app_package(std::path::Path::new(
                                &a.name,
                            ))
                    {
                        let kind_label = if super::capabilities::is_windows_app_package(
                            std::path::Path::new(&a.name),
                        ) {
                            "msix".to_string()
                        } else {
                            a.kind.clone()
                        };
                        if !windows_family_filtered_kinds.contains(&kind_label) {
                            windows_family_filtered_kinds.push(kind_label);
                        }
                        return false;
                    }
                }
            }
            #[cfg(target_os = "linux")]
            if deb.is_some() && a.kind == "deb" {
                return true;
            }
            #[cfg(target_os = "linux")]
            if bound_scanned_image {
                return a.kind == "appimage";
            }
            true
        })
        .cloned()
        .collect();
    // The previously installed file only ranks candidates of the same build
    // line first. Imported apps carry a placeholder instead of a file name.
    let previous_asset = previous
        .as_ref()
        .map(|p| p.asset_name.as_str())
        .filter(|name| !name.trim().is_empty() && *name != SYSTEM_DETECTED_ASSET);
    if eligible.is_empty()
        && detail.releases.iter().any(|asset| {
            environment.actions(asset, host).install
                == yezi_model::models::ActionAvailability::RequiresWindowsAppInstaller
        })
    {
        return Err(super::capabilities::WINDOWS_APP_INSTALLER_REQUIRED.into());
    }
    if eligible.is_empty()
        && explicit_asset_name.is_none()
        && mode == InstallMode::Update
        && !windows_family_filtered_kinds.is_empty()
    {
        let current_family = if previous
            .as_ref()
            .is_some_and(super::appx_receipt::is_installed)
        {
            "MSIX/AppX 应用包"
        } else {
            "Windows 安装程序"
        };
        return Err(super::plan::PlanError::IncompatibleUpdateFormat {
            current_family: current_family.into(),
            available_kinds: windows_family_filtered_kinds,
        }
        .to_user_message()
        .into());
    }
    #[cfg(target_os = "linux")]
    let preferred = if let Some(app) = previous.as_ref().filter(|_| {
        explicit_asset_name.is_none()
            && matches!(
                layout,
                InstalledLayout::SystemInstaller {
                    kind_hint: Some(super::AssetKind::Deb),
                    ..
                }
            )
    }) {
        Some(select_deb_build(
            &eligible,
            &app.asset_name,
            deb.as_ref(),
            host,
        )?)
    } else {
        None
    };
    let releases = &eligible;
    #[cfg(target_os = "linux")]
    let releases = preferred.as_ref().unwrap_or(releases);
    let asset = select_asset_for_plan(
        releases,
        &detail.core.repo,
        host,
        mode,
        layout,
        explicit_asset_name,
        previous_asset,
    )
    .map_err(|e| e.to_user_message())?
    .clone();
    if mode == InstallMode::Install
        && explicit_asset_name.is_none()
        && expected.is_some_and(|t| t.default_asset.as_ref() != Some(&asset.name))
    {
        return Err(AppError::ReleaseChanged);
    }
    Ok((detail, asset))
}

/// Do not break ties between different distro/product builds by filename order.
#[cfg(target_os = "linux")]
fn select_deb_build(
    releases: &[ReleaseAsset],
    previous: &str,
    identity: Option<&super::deb::Identity>,
    host: TargetHost,
) -> Result<Vec<ReleaseAsset>, String> {
    use yezi_assets::{deb_variant::DebVariant, DetectedArch};
    let old = DebVariant::parse(previous);
    let os_release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let get = |key: &str| {
        os_release
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.trim_matches(['"', '\'']))
    };
    let current = get("ID").map(|family| (family, get("VERSION_ID").unwrap_or_default()));
    let wanted = old
        .distribution
        .as_ref()
        .map(|(family, v)| (*family, v.as_str()))
        .or(current);
    let required_arch = identity
        .and_then(|id| id.architecture())
        .filter(|a| *a != DetectedArch::Universal)
        .unwrap_or(host.arch);
    let editions = |name: &str| {
        name.to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| {
                matches!(
                    *s,
                    "pro"
                        | "enterprise"
                        | "community"
                        | "client"
                        | "server"
                        | "minimal"
                        | "full"
                        | "lite"
                        | "oss"
                        | "ce"
                        | "ee"
                )
            })
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let old_editions = editions(previous);
    let old_companion = yezi_assets::vocab::is_companion_asset(&previous.to_ascii_lowercase(), "");
    let mut candidates = Vec::new();
    for asset in releases.iter().filter(|a| a.kind == "deb") {
        let arch = DetectedArch::parse_alias(&asset.arch);
        if arch.is_some_and(|a| a != DetectedArch::Universal && a != required_arch) {
            continue;
        }
        let v = DebVariant::parse(&asset.name);
        if editions(&asset.name) != old_editions
            || yezi_assets::vocab::is_companion_asset(&asset.name.to_ascii_lowercase(), "")
                != old_companion
            || old.channel.unwrap_or("stable") != v.channel.unwrap_or("stable")
        {
            continue;
        }
        let Some(distro) = v.distribution_score(wanted) else {
            continue;
        };
        let family = !old.family.is_empty() && v.family == old.family;
        let matches = identity.is_some_and(|id| id.matches_asset(asset));
        candidates.push((
            (family || matches, distro, arch == Some(required_arch)),
            asset,
            v.family,
        ));
    }
    if !candidates.iter().any(|(score, _, _)| score.0)
        && candidates
            .iter()
            .map(|(_, _, family)| family)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            > 1
    {
        return Err("多个产品的 deb 构建可能匹配，请明确选择安装包".into());
    }
    let best = candidates
        .iter()
        .map(|(score, _, _)| *score)
        .max()
        .ok_or("未找到兼容原发行版或频道的 deb，请明确选择安装包")?;
    let winners = candidates
        .into_iter()
        .filter(|(score, _, _)| *score == best)
        .map(|(_, a, _)| a.clone())
        .collect::<Vec<_>>();
    if winners.len() != 1 {
        return Err("多个 deb 构建均可能匹配，请明确选择安装包".into());
    }
    Ok(winners)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn unknown_deb_metadata_allows_a_single_candidate_but_not_an_ambiguous_build() {
    let host = TargetHost::new(
        yezi_assets::DetectedOs::Linux,
        yezi_assets::DetectedArch::X86_64,
    );
    let asset = |name: &str, arch: &str| {
        serde_json::from_value::<ReleaseAsset>(serde_json::json!({"name":name,"arch":arch,"os":"linux","size_bytes":5000000,"download_url":"https://example.invalid/file","kind":"deb"})).unwrap()
    };
    let a = asset("ChangedBrand_2.0_all.deb", "universal");
    let amd = asset("ChangedBrand_2.0_amd64.deb", "x86_64");
    let arm = asset("ChangedBrand_2.0_arm64.deb", "arm64");
    let identity = super::deb::Identity::parse("native-editor|amd64|1.0").unwrap();
    let pick = |assets: &[ReleaseAsset]| {
        select_deb_build(assets, "OldBrand_1.0_all.deb", Some(&identity), host)
            .map(|v| v[0].name.clone())
    };
    assert_eq!(pick(std::slice::from_ref(&a)).unwrap(), a.name);
    assert_eq!(
        pick(&[arm.clone(), a.clone(), amd.clone()]).unwrap(),
        amd.name
    );
    assert_eq!(
        pick(&[amd.clone(), a.clone(), arm.clone()]).unwrap(),
        amd.name
    );
    assert!(pick(&[a.clone(), asset("OtherProduct_2.0_all.deb", "universal")]).is_err());
    assert!(pick(&[arm]).is_err());
}

/// 仅下载允许显式选择其他平台的包；只有没指定文件时才按宿主择包。
pub async fn select_download_asset(
    state: &dyn InstallerHost,
    app_id: &str,
    asset_name: Option<&str>,
    missing_asset_err: &str,
) -> AppResult<(AppDetail, ReleaseAsset)> {
    select_bound_asset(state, app_id, asset_name, missing_asset_err, None).await
}

async fn select_bound_asset(
    state: &dyn InstallerHost,
    app_id: &str,
    asset_name: Option<&str>,
    missing_asset_err: &str,
    expected: Option<&ReleaseTarget>,
) -> AppResult<(AppDetail, ReleaseAsset)> {
    let clean_id = yezi_net::forge::canonical_app_id(app_id)
        .ok_or_else(|| format!("无法识别的应用标识: {}", app_id))?;
    let detail = fetch_bound_detail(state, &clean_id, asset_name, expected, false).await?;
    let asset = match asset_name {
        Some(name) => detail
            .releases
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| AppError::invalid_input("所选下载文件已不存在，请刷新详情后重新选择"))?,
        None => yezi_assets::select_best_asset_for_repo(&detail.releases, &detail.core.repo)
            .ok_or_else(|| AppError::new(missing_asset_err))?,
    }
    .clone();
    Ok((detail, asset))
}

pub(crate) async fn prepare_and_download_asset(
    hub: Option<&EventHub>,
    state: &dyn InstallerHost,
    app_id: &str,
    asset_name: Option<&str>,
    missing_asset_err: &str,
    expected: Option<&ReleaseTarget>,
) -> AppResult<PreparedDownload> {
    let mut session = DownloadSession::begin(hub, state, app_id);
    let (detail, asset) = session
        .prepare(select_bound_asset(
            state,
            app_id,
            asset_name,
            missing_asset_err,
            expected,
        ))
        .await?;
    let custom_download_dir = resolve_download_dir_async(state).await?;

    verify_release_target(state, &detail, &asset, expected)?;
    let (dest_path, actual_sha256) = session
        .transfer(&asset, custom_download_dir.as_deref(), false)
        .await
        .map_err(into_app_error)?;

    Ok(PreparedDownload {
        source_token: source_token(&detail.core.latest_version, &asset),
        asset,
        dest_path,
        actual_sha256,
    })
}

/// 仅下载编排：流式下载 + SHA-256 校验，不触发安装。
pub async fn download_only(
    hub: &EventHub,
    state: &dyn InstallerHost,
    app_id: &str,
    asset_name: Option<&str>,
) -> AppResult<DownloadAssetResult> {
    download_bound(hub, state, app_id, asset_name, None).await
}

pub async fn download_bound(
    hub: &EventHub,
    state: &dyn InstallerHost,
    app_id: &str,
    asset_name: Option<&str>,
    expected: Option<&ReleaseTarget>,
) -> AppResult<DownloadAssetResult> {
    let guard = super::blocking_io::acquire(state, app_id).await?;
    let prep = guard
        .scope(prepare_and_download_asset(
            Some(hub),
            state,
            app_id,
            asset_name,
            "该 Release 未提供可下载的产物资产",
            expected,
        ))
        .await?;

    let verified = prep
        .asset
        .sha256
        .as_deref()
        .map(|s| yezi_model::verify_sha256_str(&prep.actual_sha256, s))
        .unwrap_or(false);
    let file_name = prep
        .dest_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| prep.asset.name.clone());
    let dir = prep
        .dest_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();

    Ok(DownloadAssetResult {
        file_path: prep.dest_path,
        file_name,
        dir,
        sha256: prep.actual_sha256,
        source_token: prep.source_token,
        verified,
    })
}

#[cfg(test)]
mod tests {
    use super::check_unverified_asset_gate;
    use std::sync::{Arc, Mutex};
    use yezi_model::models::ReleaseAsset;
    use yezi_net::mirror::MirrorManager;

    fn mk_asset(url: &str, sha256: Option<&str>) -> ReleaseAsset {
        ReleaseAsset {
            upstream_id: None,
            name: "app-win64.zip".to_string(),
            download_url: url.to_string(),
            size_bytes: 1024,
            sha256: sha256.map(str::to_string),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            kind: "portable_zip".to_string(),
            recommended: false,
            actions: None,
        }
    }

    struct SelectionHost {
        selected_mirror: Option<Mutex<MirrorManager>>,
        locks: crate::installer::InstallLockRegistry,
        releases: Vec<ReleaseAsset>,
        revalidations: Mutex<Vec<bool>>,
        pause: Option<tokio::sync::Notify>,
        downloads: crate::installer::DownloadRegistry,
    }

    impl super::InstallerHost for SelectionHost {
        fn db(&self) -> Result<std::sync::MutexGuard<'_, yezi_db::Database>, String> {
            panic!("unexpected download directory lookup")
        }
        fn mirror(&self) -> &Mutex<MirrorManager> {
            self.selected_mirror.as_ref().expect("unexpected download")
        }
        fn downloads(&self) -> &crate::installer::DownloadRegistry {
            &self.downloads
        }
        fn install_locks(&self) -> &crate::installer::InstallLockRegistry {
            &self.locks
        }
        fn get_catalog_item(&self, _: &str) -> Option<yezi_model::CatalogItem> {
            panic!("unexpected catalog lookup")
        }
        fn resolve_detail<'a>(
            &'a self,
            app_id: &'a str,
            revalidate: bool,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = crate::AppResult<super::AppDetail>> + Send + 'a>,
        > {
            self.revalidations.lock().unwrap().push(revalidate);
            Box::pin(async move {
                if let Some(pause) = &self.pause {
                    pause.notify_one();
                    std::future::pending::<()>().await;
                }
                Ok(serde_json::from_value(serde_json::json!({
                    "id":app_id, "name":"app", "owner":"owner", "repo":"app",
                    "icon":"", "icon_bg":"", "description":"", "stars":0, "forks":0,
                    "license":"", "latest_version":"v1", "category":"", "category_name":"",
                    "is_verified":false, "platforms":[], "changelog":"", "readme_markdown":"",
                    "releases":self.releases
                }))
                .unwrap())
            })
        }
    }

    #[tokio::test]
    #[ignore = "script provisions an isolated HTTPS mirror, CA and ephemeral port"]
    async fn actual_manual_archive_through_trusted_https_mirror() {
        use crate::installer::downloader_http::{use_local_tls_fixture, DownloadFailure};
        use sha2::{Digest, Sha256};
        const DNS: &str = "mirror.fixture.invalid";
        let port: u16 = std::env::var("YEZI_FIXTURE_TLS_PORT")
            .unwrap()
            .parse()
            .unwrap();
        let ca = std::fs::read(std::env::var_os("YEZI_FIXTURE_TLS_CA").unwrap()).unwrap();
        let socket = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        use_local_tls_fixture(DNS, socket, &ca);
        let mut mirror = MirrorManager::new();
        assert!(mirror.set_active_mirror(&format!("https://{DNS}:{port}")));
        let host = SelectionHost {
            selected_mirror: Some(Mutex::new(mirror)),
            locks: Default::default(),
            releases: vec![],
            revalidations: Default::default(),
            pause: None,
            downloads: Default::default(),
        };
        let dir = tempfile::tempdir().unwrap();
        let id = "fixture/tool";
        let name = "tool-macos-arm64.rar";
        let valid = b"opaque manual release";
        let sha = hex::encode(Sha256::digest(valid));
        let mut asset = mk_asset(
            &format!("https://github.com/fixture/builds/releases/download/v2/{name}"),
            None,
        );
        asset.name = name.into();
        asset.kind = "other".into();
        asset.arch = "aarch64".into();
        asset.os = "macos".into();
        async fn fetch(
            host: &SelectionHost,
            id: &str,
            asset: &ReleaseAsset,
            dir: &std::path::Path,
        ) -> Result<(std::path::PathBuf, String), DownloadFailure> {
            super::DownloadSession::begin(None, host, id)
                .transfer(asset, Some(dir), false)
                .await
        }
        let (path, digest) = fetch(&host, id, &asset, dir.path()).await.unwrap();
        assert_eq!(path, dir.path().join(format!("fixturetool_{name}")));
        assert_eq!(std::fs::read(&path).unwrap(), valid);
        assert_eq!(digest, sha);
        asset.sha256 = Some(sha.clone());
        assert_eq!(fetch(&host, id, &asset, dir.path()).await.unwrap().0, path); // no HTTP
        std::fs::write(&path, b"obsolete cached build").unwrap();
        assert!(
            matches!(fetch(&host,id,&asset,dir.path()).await,Err(DownloadFailure::Failed(message)) if message.contains("404"))
        );
        assert!(matches!(
            fetch(&host, id, &asset, dir.path()).await,
            Err(DownloadFailure::Tampered(_))
        ));
        // The obsolete pre-existing destination is not returned or overwritten by
        // unverified bytes. Only the staging file belongs to this failed attempt.
        assert_eq!(std::fs::read(&path).unwrap(), b"obsolete cached build");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        let (new_path, confirmed) = fetch(&host, id, &asset, dir.path()).await.unwrap();
        assert_eq!((new_path, confirmed), (path, sha));
        assert_eq!(
            host.downloads.snapshot()[0].state,
            yezi_model::models::DownloadState::Verified
        );
    }

    #[tokio::test]
    async fn file_verdict_ends_only_a_download_not_an_install() {
        use crate::installer::TestInstallerHost;
        use sha2::{Digest, Sha256};
        use yezi_model::models::DownloadState::{Installing, Verified, Verifying};
        use yezi_net::events::CoreEvent;

        let host = TestInstallerHost::new(yezi_db::Database::open_in_memory().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"verified cached file";
        let hash = hex::encode(Sha256::digest(bytes));
        let asset = mk_asset("https://example.invalid/tools.zip", Some(&hash));
        std::fs::write(dir.path().join("ownerapp_app-win64.zip"), bytes).unwrap();
        for install in [false, true] {
            let hub = super::EventHub::new(16);
            let mut events = hub.subscribe();
            super::DownloadSession::begin(Some(&hub), &host, "owner/app")
                .transfer(&asset, Some(dir.path()), install)
                .await
                .unwrap();
            let mut states = vec![];
            while let Ok(CoreEvent::DownloadProgress(event)) = events.try_recv() {
                states.push(event.state);
            }
            if install {
                assert_eq!(states, [Verifying, Verified, Installing]);
            } else {
                assert_eq!(states, [Verifying, Verified]);
            }
            assert_eq!(host.downloads.snapshot()[0].is_terminal(), !install);
            assert!(host
                .db
                .lock()
                .unwrap()
                .get_installed_app("owner/app")
                .unwrap()
                .is_none());
        }
    }

    #[tokio::test]
    async fn cached_verification_cancellation_blocks_install_handoff() {
        use crate::installer::TestInstallerHost;
        use sha2::{Digest, Sha256};
        use yezi_model::models::DownloadState;
        use yezi_net::events::CoreEvent;

        use std::future::Future;
        use std::task::{Context, Wake, Waker};

        // Cancel synchronously on the first event, not on a later poll of
        // a competing task that may lose the race with the cached hash.
        struct CancelOnProgress(Arc<TestInstallerHost>);
        impl Wake for CancelOnProgress {
            fn wake(self: Arc<Self>) {
                assert!(self.0.downloads.cancel_attempt("owner/app", Some(12)));
            }
        }
        let host = Arc::new(TestInstallerHost::new(
            yezi_db::Database::open_in_memory().unwrap(),
        ));
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"local cached file";
        let hash = hex::encode(Sha256::digest(bytes));
        let asset = mk_asset("https://example.invalid/tools.zip", Some(&hash));
        std::fs::write(dir.path().join("ownerapp_app-win64.zip"), bytes).unwrap();
        let hub = super::EventHub::new(16);
        let mut events = hub.subscribe();
        let mut first = std::pin::pin!(events.recv());
        let waker = Waker::from(Arc::new(CancelOnProgress(Arc::clone(&host))));
        assert!(first
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
            .is_pending());
        let result = crate::installer::with_download_attempt(Some(12), async {
            super::DownloadSession::begin(Some(&hub), host.as_ref(), "owner/app")
                .transfer(&asset, Some(dir.path()), true)
                .await
        })
        .await;
        let CoreEvent::DownloadProgress(event) = first.await.unwrap() else {
            panic!("expected progress");
        };
        assert_eq!(event.state, DownloadState::Verifying);
        assert_eq!(event.attempt_id, Some(12));
        assert!(super::into_app_error(result.unwrap_err()).is_cancelled());
        assert_eq!(host.downloads.snapshot()[0].state, DownloadState::Cancelled);
        assert!(host
            .db
            .lock()
            .unwrap()
            .get_installed_app("owner/app")
            .unwrap()
            .is_none());
    }

    #[test]
    fn receipt_source_token_matches_public_wire_fixture_without_exposing_url() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/download_source_token.json"
        ))
        .unwrap();
        let f = fixture["fields"].as_array().unwrap();
        let mut sample = mk_asset(f[3].as_str().unwrap(), None);
        sample.name = f[2].as_str().unwrap().into();
        sample.size_bytes = f[4].as_str().unwrap().parse().unwrap();
        sample.upstream_id = Some(f[1].as_str().unwrap().to_string());
        assert_eq!(
            super::source_token(f[0].as_str().unwrap(), &sample).as_deref(),
            fixture["sha256"].as_str()
        );
        sample.upstream_id = None;
        assert!(super::source_token(f[0].as_str().unwrap(), &sample).is_none());
    }

    #[tokio::test]
    async fn download_only_honors_exact_choice_and_never_substitutes_after_removal() {
        let mut local = mk_asset("mock:local", None);
        local.os = yezi_assets::current_target_os().into();
        local.arch = yezi_assets::current_target_arch().into();
        local.name = "app.zip".into();
        let mut other = mk_asset("mock:other", None);
        other.os = if local.os == "windows" {
            "linux"
        } else {
            "windows"
        }
        .into();
        other.name = "App.zip".into();

        let mut host = SelectionHost {
            selected_mirror: None,
            locks: Default::default(),
            releases: vec![local.clone(), other.clone()],
            revalidations: Mutex::default(),
            pause: None,
            downloads: Default::default(),
        };
        let (_, selected) =
            super::select_download_asset(&host, "owner/app", Some(&other.name), "missing")
                .await
                .unwrap();
        assert_eq!(selected.download_url, other.download_url);
        let (_, automatic) = super::select_download_asset(&host, "owner/app", None, "missing")
            .await
            .unwrap();
        assert_eq!(automatic.download_url, local.download_url);

        host.releases.pop();
        let hub = super::EventHub::new(4);
        let mut events = hub.subscribe();
        let err = super::download_only(&hub, &host, "owner/app", Some(&other.name))
            .await
            .unwrap_err();
        assert_eq!(err.kind(), crate::AppErrorKind::InvalidInput);
        assert!(matches!(
            events.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        ));
        assert_eq!(*host.revalidations.lock().unwrap(), [false, true, false]);
    }

    #[tokio::test]
    async fn download_only_cancel_at_release_lookup_finishes_without_fetching_asset() {
        let host = SelectionHost {
            selected_mirror: None,
            locks: Default::default(),
            releases: vec![],
            revalidations: Default::default(),
            pause: Some(Default::default()),
            downloads: Default::default(),
        };
        let hub = super::EventHub::new(8);
        let mut events = hub.subscribe();
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            tokio::join!(
                crate::installer::with_download_attempt(
                    Some(9),
                    super::download_only(&hub, &host, "Owner/App", None)
                ),
                async {
                    host.pause.as_ref().unwrap().notified().await;
                    assert!(host.downloads.cancel_attempt("owner/app", Some(9)));
                }
            )
        })
        .await
        .unwrap();
        assert!(result.unwrap_err().is_cancelled());
        assert!(!host.downloads.cancel_attempt("owner/app", Some(9)));
        assert!(host.locks.try_acquire("owner/app").is_ok());
        let yezi_net::events::CoreEvent::DownloadProgress(frame) = events.try_recv().unwrap()
        else {
            panic!("missing cancellation")
        };
        assert_eq!(frame.attempt_id, Some(9));
        assert_eq!(frame.state, yezi_model::models::DownloadState::Cancelled);
        assert_eq!(host.downloads.snapshot()[0].state, frame.state);
    }

    #[test]
    fn unverified_asset_is_blocked_unless_explicitly_allowed() {
        let no_sha = mk_asset("https://example.com/a.exe", None);
        let err_false = check_unverified_asset_gate("owner/repo", &no_sha, false)
            .expect_err("missing sha256 with allow_unverified=false must be rejected");
        assert_eq!(err_false.kind(), crate::AppErrorKind::UnverifiedChecksum);
        assert!(err_false.is_unverified_checksum());
        assert!(err_false
            .to_string()
            .starts_with("unverified-asset-required:"));

        let blank_sha = mk_asset("https://example.com/a.exe", Some("   "));
        let err_blank = check_unverified_asset_gate("owner/repo", &blank_sha, false).unwrap_err();
        assert_eq!(err_blank.kind(), crate::AppErrorKind::UnverifiedChecksum);

        assert!(check_unverified_asset_gate("owner/repo", &no_sha, true).is_ok());
        assert!(check_unverified_asset_gate("owner/repo", &blank_sha, true).is_ok());
    }

    #[test]
    fn verified_asset_passes_regardless_of_allow_unverified() {
        let with_sha = mk_asset(
            "https://example.com/a.exe",
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        );
        assert!(check_unverified_asset_gate("owner/repo", &with_sha, false).is_ok());
        assert!(check_unverified_asset_gate("owner/repo", &with_sha, true).is_ok());
    }

    #[test]
    fn tampered_verdict_survives_late_cancel() {
        use super::DownloadFailure::{Cancelled, Failed, Tampered};
        let tampered = || Tampered("SHA-256 mismatch".into());
        assert!(!super::apply_late_cancel::<()>(&Err(tampered()), true));
        let err = super::into_app_error(tampered());
        assert_eq!(err.kind(), crate::AppErrorKind::IntegrityMismatch);
        assert!(!err.is_cancelled());
        assert!(err.to_string().contains("SHA-256 mismatch"));
        assert!(!super::apply_late_cancel::<()>(
            &Err(Failed("timeout".into())),
            true
        ));
        assert!(super::into_app_error(Cancelled("cancelled".into())).is_cancelled());
    }

    #[tokio::test]
    async fn windows_packaging_family_switch_does_not_emit_os_mismatch_error() {
        struct FamilyHost {
            db: Mutex<yezi_db::Database>,
            mirror: Mutex<MirrorManager>,
            locks: crate::installer::InstallLockRegistry,
            downloads: crate::installer::DownloadRegistry,
            releases: Vec<ReleaseAsset>,
        }
        impl super::InstallerHost for FamilyHost {
            fn db(&self) -> Result<std::sync::MutexGuard<'_, yezi_db::Database>, String> {
                self.db.lock().map_err(|e| e.to_string())
            }
            fn mirror(&self) -> &Mutex<MirrorManager> {
                &self.mirror
            }
            fn downloads(&self) -> &crate::installer::DownloadRegistry {
                &self.downloads
            }
            fn install_locks(&self) -> &crate::installer::InstallLockRegistry {
                &self.locks
            }
            fn get_catalog_item(&self, _: &str) -> Option<yezi_model::CatalogItem> {
                None
            }
            fn resolve_detail<'a>(
                &'a self,
                app_id: &'a str,
                _revalidate: bool,
            ) -> std::pin::Pin<
                Box<
                    dyn std::future::Future<Output = crate::AppResult<super::AppDetail>>
                        + Send
                        + 'a,
                >,
            > {
                Box::pin(async move {
                    Ok(serde_json::from_value(serde_json::json!({
                        "id": app_id, "name": "WinApp", "owner": "acme", "repo": "winapp",
                        "icon": "", "icon_bg": "", "description": "", "stars": 0, "forks": 0,
                        "license": "", "latest_version": "2.0.0", "category": "", "category_name": "",
                        "is_verified": false, "platforms": [], "changelog": "", "readme_markdown": "",
                        "releases": self.releases
                    }))
                    .unwrap())
                })
            }
        }

        let db = yezi_db::Database::open_in_memory().unwrap();
        let installed = yezi_model::models::InstalledApp {
            app_id: "acme/winapp".into(),
            app_name: "WinApp".into(),
            version: "1.0.0".into(),
            version_source: yezi_model::models::VersionSource::Auto,
            installed_at: 1,
            install_method: "msi".into(),
            install_scope: Some(yezi_model::models::InstallScope::SystemInstaller),
            install_path: r"C:\Program Files\WinApp\winapp.exe".into(),
            asset_name: "WinApp-1.0.0-x64.msi".into(),
            asset_sha256: "abc".into(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        };
        db.save_installed_app(&installed).unwrap();
        let mut msix = mk_asset("https://example.com/WinApp-2.0.0-x64.msix", None);
        msix.name = "WinApp-2.0.0-x64.msix".into();
        msix.kind = "setup_exe".into();
        let host = FamilyHost {
            db: Mutex::new(db),
            mirror: Mutex::new(MirrorManager::new()),
            locks: Default::default(),
            downloads: Default::default(),
            releases: vec![msix],
        };
        let target = yezi_assets::TargetHost::new(
            yezi_assets::DetectedOs::Windows,
            yezi_assets::DetectedArch::X86_64,
        );
        let layout = crate::installer::plan::InstalledLayout::SystemInstaller {
            install_path: std::path::PathBuf::from(&installed.install_path),
            kind_hint: Some(crate::installer::AssetKind::Msi),
            has_uninstaller: true,
        };
        let err = super::select_download_asset_with_plan(
            &host,
            "acme/winapp",
            yezi_model::models::InstallMode::Update,
            &layout,
            None,
            target,
        )
        .await
        .expect_err("automatic Win32 -> MSIX switch must not silently cross families");
        assert!(
            !err.contains("该 Release 未提供匹配当前操作系统的安装包资产"),
            "unexpected OS mismatch message: {err}"
        );
        assert!(
            err.contains("msix"),
            "expected available format hint: {err}"
        );
    }
}
