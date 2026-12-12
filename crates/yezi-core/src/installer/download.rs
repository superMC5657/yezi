use super::plan::{select_asset_for_plan, InstalledLayout};
use super::InstallMode;
use crate::events::EventHub;
use crate::models::{
    AppDetail, DownloadProgressEventExt, DownloadProgressPayload, DownloadState, ReleaseAsset,
};
use crate::release_assets::TargetHost;
use crate::{AppError, AppResult, AppState};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadAssetResult {
    pub file_path: std::path::PathBuf,
    pub file_name: String,
    pub dir: std::path::PathBuf,
    pub sha256: String,
    pub verified: bool,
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

pub fn resolve_download_dir(state: &AppState) -> Option<std::path::PathBuf> {
    if let Ok(db) = state.db() {
        if let Ok(Some(s)) = db.get_setting("download_dir") {
            let t = s.trim();
            if !t.is_empty() {
                return Some(super::paths::expand_env_path(t));
            }
        }
    }
    None
}

/// 直连失败时的 GitHub 公共镜像回退编排核心（纯异步可测）。
pub(crate) async fn download_asset_with_fallback_using<F, Fut>(
    resolved: &crate::mirror::ResolvedDownloadUrl,
    app_id: &str,
    asset: &ReleaseAsset,
    mut on_fallback: impl FnMut(&str),
    mut fetch: F,
) -> Result<(std::path::PathBuf, String), String>
where
    F: FnMut(String, Vec<String>) -> Fut,
    Fut: std::future::Future<Output = Result<(std::path::PathBuf, String), String>>,
{
    let download_res = fetch(resolved.url.clone(), resolved.bypass_hosts()).await;

    match download_res {
        Ok(ok) => Ok(ok),
        Err(e) => {
            if e.starts_with(super::DOWNLOAD_CANCELLED_MARKER) {
                return Err(e);
            }
            let is_github = crate::mirror::is_github_domain(&asset.download_url);
            let is_direct = resolved.bypass_proxy_host.is_none();
            if is_github && is_direct {
                let fallback = crate::mirror::wrap_gh_proxy_resolved(&asset.download_url);
                let fallback_url = fallback.url.clone();
                let mut ev = crate::z_log::WideEvent::new("download", "mirror fallback");
                ev.field("id", app_id)
                    .field("file", crate::log_support::file_base(&asset.name))
                    .field("reason", crate::log_support::short_reason(&e))
                    .dev_url("url", &fallback_url);
                ev.warn();
                on_fallback("直连通道不稳定，正在切换公共加速镜像自动重试...");
                fetch(fallback_url, fallback.bypass_hosts())
                    .await
                    .map_err(|fallback_err| {
                        if fallback_err.starts_with(super::DOWNLOAD_CANCELLED_MARKER) {
                            fallback_err
                        } else {
                            format!("下载失败（直连: {}；镜像重试: {}）", e, fallback_err)
                        }
                    })
            } else {
                Err(e)
            }
        }
    }
}

/// 下载通道错误转为 [`AppError`]：带 [`super::DOWNLOAD_CANCELLED_MARKER`] 前缀的归为
/// [`AppError::Cancelled`]，其余为普通失败。
pub(crate) fn into_app_error(err: String) -> AppError {
    if err.starts_with(super::DOWNLOAD_CANCELLED_MARKER) {
        AppError::cancelled(err)
    } else {
        AppError::new(err)
    }
}

/// 安装与仅下载共用的下载通道：经用户配置镜像加速、流式 SHA-256 校验与镜像兜底重试。
pub async fn download_asset_with_fallback(
    hub: Option<&EventHub>,
    state: &AppState,
    app_id: &str,
    asset: &ReleaseAsset,
    custom_download_dir: Option<&std::path::Path>,
) -> Result<(std::path::PathBuf, String), String> {
    let resolved = {
        let mirror = state.mirror.lock().map_err(|e| e.to_string())?;
        mirror.rewrite_installer_asset_url_resolved(&asset.download_url)
    };
    let (guard, cancel_rx) = state.downloads.register(app_id);

    let res = download_asset_with_fallback_using(
        &resolved,
        app_id,
        asset,
        |msg| {
            let payload = DownloadProgressPayload {
                task_id: app_id.to_string(),
                downloaded_bytes: 0,
                total_bytes: 0,
                speed_bytes_per_sec: 0,
                state: DownloadState::Downloading,
                message: Some(msg.to_string()),
                file_name: Some(asset.name.clone()),
            };
            state.downloads.record_progress(&payload);
            if let Some(hub) = hub {
                payload.emit(hub);
            }
        },
        |url, bypass_hosts| {
            let cancel_rx = cancel_rx.clone();
            async move {
                super::downloader_http::download_with_progress_opt(
                    hub,
                    Some(&state.downloads),
                    super::DownloadRequest {
                        task_id: app_id,
                        download_url: &url,
                        bypass_proxy_hosts: &bypass_hosts,
                        asset_name: &asset.name,
                        expected_sha256: asset.sha256.as_deref(),
                        custom_download_dir,
                    },
                    Some(cancel_rx),
                )
                .await
            }
        },
    )
    .await;
    drop(guard);
    res
}

pub(crate) struct PreparedDownload {
    pub asset: ReleaseAsset,
    pub dest_path: std::path::PathBuf,
    pub actual_sha256: String,
}

/// 拉取应用详情（自动择包时绕过 TTL 做条件请求重验，防止回退到已知过期旧版）。
pub(crate) async fn fetch_detail_for_install(
    state: &AppState,
    sources: crate::repositories::DetailSources<'_>,
    clean_id: &str,
    explicit_asset_name: Option<&str>,
) -> Result<AppDetail, String> {
    if explicit_asset_name.is_none() {
        crate::repositories::detail_service::resolve_app_detail_revalidated(
            state, sources, clean_id,
        )
        .await
        .map_err(|e| e.to_string())
    } else {
        crate::repositories::detail_service::resolve_app_detail(state, sources, clean_id, false)
            .await
            .map_err(|e| e.to_string())
    }
}

/// 获取详情并结合布局亲和度择取待下载资产。
pub(crate) async fn select_download_asset_with_plan(
    state: &AppState,
    sources: crate::repositories::DetailSources<'_>,
    clean_id: &str,
    mode: InstallMode,
    layout: &InstalledLayout,
    explicit_asset_name: Option<&str>,
    host: TargetHost,
) -> Result<(AppDetail, ReleaseAsset), String> {
    let detail = fetch_detail_for_install(state, sources, clean_id, explicit_asset_name).await?;
    let asset = select_asset_for_plan(
        &detail.releases,
        &detail.core.repo,
        host,
        mode,
        layout,
        explicit_asset_name,
    )
    .map_err(|e| e.to_user_message())?
    .clone();
    Ok((detail, asset))
}

/// 获取详情并择取待下载资产（默认安装语义，供仅下载与存量测试共用）。
pub(crate) async fn select_download_asset_with_sources(
    state: &AppState,
    sources: crate::repositories::DetailSources<'_>,
    app_id: &str,
    asset_name: Option<&str>,
    missing_asset_err: &str,
) -> Result<(AppDetail, ReleaseAsset), String> {
    let clean_id = crate::forge::canonical_app_id(app_id)
        .ok_or_else(|| format!("无法识别的应用标识: {}", app_id))?;
    let detail = fetch_detail_for_install(state, sources, &clean_id, asset_name).await?;
    let selected_asset = if let Some(target_name) = asset_name {
        detail
            .releases
            .iter()
            .find(|r| r.name == target_name)
            .cloned()
    } else {
        None
    };

    let asset = selected_asset
        .or_else(|| {
            crate::release_assets::select_best_asset_for_repo(&detail.releases, &detail.core.repo)
                .cloned()
        })
        .ok_or_else(|| missing_asset_err.to_string())?;

    Ok((detail, asset))
}

pub(crate) async fn prepare_and_download_asset(
    hub: Option<&EventHub>,
    state: &AppState,
    app_id: &str,
    asset_name: Option<&str>,
    missing_asset_err: &str,
) -> Result<PreparedDownload, String> {
    let custom_download_dir = resolve_download_dir(state);
    let (_, asset) = select_download_asset_with_sources(
        state,
        crate::repositories::DetailSources::default(),
        app_id,
        asset_name,
        missing_asset_err,
    )
    .await?;

    let (dest_path, actual_sha256) =
        download_asset_with_fallback(hub, state, app_id, &asset, custom_download_dir.as_deref())
            .await?;

    Ok(PreparedDownload {
        asset,
        dest_path,
        actual_sha256,
    })
}

/// 仅下载编排：流式下载 + SHA-256 校验，不触发安装。
pub async fn download_only(
    hub: &EventHub,
    state: &AppState,
    app_id: &str,
    asset_name: Option<&str>,
) -> AppResult<DownloadAssetResult> {
    let prep = prepare_and_download_asset(
        Some(hub),
        state,
        app_id,
        asset_name,
        "该 Release 未提供可下载的产物资产",
    )
    .await?;

    let verified = prep
        .asset
        .sha256
        .as_deref()
        .map(|s| crate::verify_sha256_str(&prep.actual_sha256, s))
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
        verified,
    })
}

#[cfg(test)]
mod tests {
    use super::{check_unverified_asset_gate, download_asset_with_fallback_using};
    use crate::mirror::MirrorManager;
    use crate::models::ReleaseAsset;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    fn mk_asset(url: &str, sha256: Option<&str>) -> ReleaseAsset {
        ReleaseAsset {
            name: "app-win64.zip".to_string(),
            download_url: url.to_string(),
            size_bytes: 1024,
            sha256: sha256.map(str::to_string),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            kind: "portable_zip".to_string(),
            recommended: false,
        }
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

    type AttemptLog = Arc<Mutex<Vec<(String, Vec<String>)>>>;

    #[tokio::test]
    async fn github_direct_failure_falls_back_to_public_mirror_with_bypass_host() {
        let mirror = MirrorManager::new();
        let asset = mk_asset(
            "https://github.com/owner/repo/releases/download/v1.0.0/app-win64.zip",
            None,
        );
        let resolved = mirror.rewrite_installer_asset_url_resolved(&asset.download_url);
        assert!(resolved.bypass_proxy_host.is_none());

        let attempts: AttemptLog = Arc::new(Mutex::new(Vec::new()));
        let attempts_cb = Arc::clone(&attempts);
        let mut fallback_notices = Vec::new();

        let (path, sha) = download_asset_with_fallback_using(
            &resolved,
            "owner/repo",
            &asset,
            |msg| fallback_notices.push(msg.to_string()),
            |url, bypass| {
                let attempts_cb = Arc::clone(&attempts_cb);
                async move {
                    let idx = {
                        let mut g = attempts_cb.lock().unwrap();
                        g.push((url.clone(), bypass.clone()));
                        g.len()
                    };
                    if idx == 1 {
                        Err("connection reset".to_string())
                    } else {
                        Ok((PathBuf::from("ok.zip"), "abc123".to_string()))
                    }
                }
            },
        )
        .await
        .expect("mirror fallback should recover after direct failure");

        assert_eq!(path, PathBuf::from("ok.zip"));
        assert_eq!(sha, "abc123");
        assert_eq!(fallback_notices.len(), 1);
        let calls = attempts.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, asset.download_url);
        assert!(calls[0].1.is_empty());
        assert!(calls[1].0.contains("github.com/owner/repo") && calls[1].0 != asset.download_url);
        assert!(!calls[1].1.is_empty());
    }

    #[tokio::test]
    async fn github_direct_and_fallback_both_fail_reports_combined_error() {
        let mirror = MirrorManager::new();
        let asset = mk_asset(
            "https://github.com/owner/repo/releases/download/v1.0.0/app-win64.zip",
            None,
        );
        let resolved = mirror.rewrite_installer_asset_url_resolved(&asset.download_url);

        let err = download_asset_with_fallback_using(
            &resolved,
            "owner/repo",
            &asset,
            |_| {},
            |url, _| async move {
                if url == "https://github.com/owner/repo/releases/download/v1.0.0/app-win64.zip" {
                    Err("direct timeout".to_string())
                } else {
                    Err("mirror 502".to_string())
                }
            },
        )
        .await
        .expect_err("both direct and fallback failures must return Err");

        assert!(err.contains("direct timeout"), "{err}");
        assert!(err.contains("mirror 502"), "{err}");
    }

    #[tokio::test]
    async fn non_github_or_already_mirrored_download_does_not_fallback() {
        let direct = MirrorManager::new();
        let cb_asset = mk_asset(
            "https://codeberg.org/owner/repo/releases/download/v1/app.zip",
            None,
        );
        let cb_resolved = direct.rewrite_installer_asset_url_resolved(&cb_asset.download_url);
        let cb_calls = Arc::new(Mutex::new(0usize));
        let cb_calls_inner = Arc::clone(&cb_calls);
        let err = download_asset_with_fallback_using(
            &cb_resolved,
            "codeberg:owner/repo",
            &cb_asset,
            |_| panic!("non-GitHub asset must not emit fallback notice"),
            |_, _| {
                let c = Arc::clone(&cb_calls_inner);
                async move {
                    *c.lock().unwrap() += 1;
                    Err("codeberg 503".to_string())
                }
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err, "codeberg 503");
        assert_eq!(*cb_calls.lock().unwrap(), 1);

        let mut ghproxy = MirrorManager::new();
        assert!(ghproxy.set_active_mirror("ghproxy"));
        let gh_asset = mk_asset(
            "https://github.com/owner/repo/releases/download/v1/app.zip",
            None,
        );
        let gh_resolved = ghproxy.rewrite_installer_asset_url_resolved(&gh_asset.download_url);
        assert!(gh_resolved.bypass_proxy_host.is_some());
        let gh_calls = Arc::new(Mutex::new(0usize));
        let gh_calls_inner = Arc::clone(&gh_calls);
        let err2 = download_asset_with_fallback_using(
            &gh_resolved,
            "owner/repo",
            &gh_asset,
            |_| panic!("already-mirrored request must not double-fallback"),
            |_, _| {
                let c = Arc::clone(&gh_calls_inner);
                async move {
                    *c.lock().unwrap() += 1;
                    Err("mirror failed".to_string())
                }
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err2, "mirror failed");
        assert_eq!(*gh_calls.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn cancelled_direct_download_never_falls_back_to_mirror() {
        let direct = MirrorManager::new();
        let asset = mk_asset(
            "https://github.com/owner/repo/releases/download/v1.0.0/app-win64.zip",
            None,
        );
        let resolved = direct.rewrite_installer_asset_url_resolved(&asset.download_url);
        let calls = Arc::new(Mutex::new(0usize));
        let calls_inner = Arc::clone(&calls);

        let err = download_asset_with_fallback_using(
            &resolved,
            "owner/repo",
            &asset,
            |_| panic!("cancelled download must not emit fallback notice"),
            |_, _| {
                let c = Arc::clone(&calls_inner);
                async move {
                    *c.lock().unwrap() += 1;
                    Err(format!(
                        "{} 下载已取消",
                        crate::installer::DOWNLOAD_CANCELLED_MARKER
                    ))
                }
            },
        )
        .await
        .unwrap_err();

        assert!(err.starts_with(crate::installer::DOWNLOAD_CANCELLED_MARKER));
        assert_eq!(*calls.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn select_download_asset_revalidates_past_ttl_and_blocks_stale_downgrade() {
        use super::select_download_asset_with_sources;
        use crate::models::{AppCore, AppDetail};
        use crate::repositories::DetailSources;
        use crate::test_support::{serve, Reply};

        fn cached_v021_detail() -> AppDetail {
            AppDetail {
                core: AppCore {
                    id: "acme/tool".to_string(),
                    name: "Tool".to_string(),
                    description_en: None,
                    owner: "acme".to_string(),
                    repo: "tool".to_string(),
                    icon: String::new(),
                    icon_bg: String::new(),
                    description: "Real tool".to_string(),
                    stars: 1,
                    forks: 0,
                    license: "MIT".to_string(),
                    latest_version: "v0.2.1".to_string(),
                    category: "external".to_string(),
                    category_name: "跨平台开源".to_string(),
                    is_verified: false,
                    forge: Some("github".to_string()),
                    forge_host: Some("github.com".to_string()),
                    homepage: None,
                    platforms: vec!["windows".to_string()],
                    is_cataloged: None,
                    source: None,
                    status: None,
                    added_at: None,
                    alternatives: Vec::new(),
                },
                changelog: "## v0.2.1".to_string(),
                readme_markdown: "# Tool".to_string(),
                readme_variants: None,
                releases: vec![mk_asset(
                    "https://github.com/acme/tool/releases/download/v0.2.1/app-setup.exe",
                    None,
                )],
                cached_at: Some(crate::now_secs()),
                is_stale: None,
                is_private: false,
            }
        }

        let state = crate::AppState::test_with(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
        );
        state
            .db()
            .unwrap()
            .save_app_detail("acme/tool", &cached_v021_detail())
            .unwrap();

        let srv_ok = serve(|req| {
            if req.contains("/releases/latest") {
                Reply::ok(
                    serde_json::json!({
                        "tag_name": "v0.2.3",
                        "body": "new",
                        "assets": [
                            {
                                "name": "tool-0.2.3-setup.exe",
                                "size": 20_000_000,
                                "browser_download_url": "https://github.com/acme/tool/releases/download/v0.2.3/tool-0.2.3-setup.exe"
                            },
                            {
                                "name": "tool-0.2.3.dmg",
                                "size": 20_000_000,
                                "browser_download_url": "https://github.com/acme/tool/releases/download/v0.2.3/tool-0.2.3.dmg"
                            },
                            {
                                "name": "tool-0.2.3.AppImage",
                                "size": 20_000_000,
                                "browser_download_url": "https://github.com/acme/tool/releases/download/v0.2.3/tool-0.2.3.AppImage"
                            }
                        ]
                    })
                    .to_string(),
                )
            } else if req.contains("/readme") {
                Reply::ok("# Tool")
            } else {
                Reply::ok(
                    r#"{"name":"tool","stargazers_count":7,"forks_count":3,"default_branch":"main"}"#,
                )
            }
        })
        .await;
        let sources_ok = DetailSources {
            github_api_base: Some(&srv_ok.base),
            forge: None,
        };
        let (detail, asset) = select_download_asset_with_sources(
            &state,
            sources_ok,
            "acme/tool",
            None,
            "missing asset",
        )
        .await
        .expect("revalidation should fetch v0.2.3 asset");
        let expected_asset = match std::env::consts::OS {
            "windows" => "tool-0.2.3-setup.exe",
            "macos" => "tool-0.2.3.dmg",
            "linux" => "tool-0.2.3.AppImage",
            other => panic!("unsupported test target OS: {other}"),
        };
        assert_eq!(detail.core.latest_version, "v0.2.3");
        assert_eq!(asset.name, expected_asset);

        let state_offline = crate::AppState::test_with(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
        );
        {
            let db = state_offline.db().unwrap();
            let mut old = cached_v021_detail();
            old.releases[0].size_bytes = 20_000_000;
            db.save_app_detail("acme/tool", &old).unwrap();
            db.save_update_check(&crate::db::UpdateCheckRow {
                app_id: "acme/tool".to_string(),
                app_name: "Tool".to_string(),
                installed_version: "v0.2.0".to_string(),
                latest_version: "v0.2.3".to_string(),
                has_update: true,
                changelog: String::new(),
                icon: None,
                icon_bg: None,
                checked_at: crate::now_secs(),
            })
            .unwrap();
        }
        let srv_fail = serve(|_| Reply::status("500 Internal Server Error")).await;
        let sources_fail = DetailSources {
            github_api_base: Some(&srv_fail.base),
            forge: None,
        };
        let err = select_download_asset_with_sources(
            &state_offline,
            sources_fail,
            "acme/tool",
            None,
            "missing asset",
        )
        .await
        .expect_err("stale fallback behind known update_results must be rejected");
        assert!(err.contains("v0.2.3"), "{err}");
        assert!(err.contains("v0.2.1"), "{err}");
    }
}
