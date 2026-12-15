use super::downloader_http::DownloadFailure;
use super::plan::{select_asset_for_plan, InstalledLayout};
use super::InstallMode;
use super::InstallerHost;
use crate::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use yezi_assets::TargetHost;
use yezi_model::models::{AppDetail, DownloadProgressPayload, DownloadState, ReleaseAsset};
use yezi_net::events::{DownloadProgressEventExt, EventHub};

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

pub fn resolve_download_dir(state: &dyn InstallerHost) -> Option<std::path::PathBuf> {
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
    resolved: &yezi_net::mirror::ResolvedDownloadUrl,
    app_id: &str,
    asset: &ReleaseAsset,
    mut on_fallback: impl FnMut(&str),
    mut fetch: F,
) -> Result<(std::path::PathBuf, String), DownloadFailure>
where
    F: FnMut(String, Vec<String>) -> Fut,
    Fut: std::future::Future<Output = Result<(std::path::PathBuf, String), DownloadFailure>>,
{
    let download_res = fetch(resolved.url.clone(), resolved.bypass_hosts()).await;

    match download_res {
        Ok(ok) => Ok(ok),
        Err(DownloadFailure::Failed(e)) => {
            let is_github = yezi_net::mirror::is_github_domain(&asset.download_url);
            let is_direct = resolved.bypass_proxy_host.is_none();
            if is_github && is_direct {
                let fallback = yezi_net::mirror::wrap_gh_proxy_resolved(&asset.download_url);
                let fallback_url = fallback.url.clone();
                let mut ev = yezi_net::z_log::WideEvent::new("download", "mirror fallback");
                ev.field("id", app_id)
                    .field("file", yezi_net::log_support::file_base(&asset.name))
                    .field("reason", yezi_net::log_support::short_reason(&e))
                    .dev_url("url", &fallback_url);
                ev.warn();
                on_fallback("直连通道不稳定，正在切换公共加速镜像自动重试...");
                fetch(fallback_url, fallback.bypass_hosts())
                    .await
                    .map_err(|fallback_err| match fallback_err {
                        DownloadFailure::Failed(reason) => DownloadFailure::Failed(format!(
                            "下载失败（直连: {}；镜像重试: {}）",
                            e, reason
                        )),
                        verdict => verdict,
                    })
            } else {
                Err(DownloadFailure::Failed(e))
            }
        }
        Err(verdict) => Err(verdict),
    }
}

pub(crate) fn into_app_error(err: DownloadFailure) -> AppError {
    match err {
        DownloadFailure::Cancelled(msg) => AppError::cancelled(msg),
        DownloadFailure::Failed(msg) | DownloadFailure::Tampered(msg) => AppError::new(msg),
    }
}

fn apply_late_cancel<T>(res: &Result<T, DownloadFailure>, cancelled: bool) -> bool {
    cancelled && matches!(res, Ok(_) | Err(DownloadFailure::Failed(_)))
}

/// 安装与仅下载共用的下载通道：经用户配置镜像加速、流式 SHA-256 校验与镜像兜底重试。
pub(super) async fn download_asset_with_fallback(
    hub: Option<&EventHub>,
    state: &dyn InstallerHost,
    app_id: &str,
    asset: &ReleaseAsset,
    custom_download_dir: Option<&std::path::Path>,
    install_after_download: bool,
) -> Result<(std::path::PathBuf, String), DownloadFailure> {
    let resolved = {
        let mirror = state.mirror().lock().map_err(|e| e.to_string())?;
        mirror.rewrite_installer_asset_url_resolved(&asset.download_url)
    };
    let (guard, cancel_rx) = state.downloads().register(app_id);

    let res = download_asset_with_fallback_using(
        &resolved,
        app_id,
        asset,
        |msg| {
            let payload = DownloadProgressPayload {
                attempt_id: super::downloader_http::attempt_id(),
                task_id: app_id.to_string(),
                downloaded_bytes: 0,
                total_bytes: 0,
                speed_bytes_per_sec: 0,
                state: DownloadState::Downloading,
                message: Some(msg.to_string()),
                file_name: Some(asset.name.clone()),
            };
            state.downloads().record_progress(&payload);
            if let Some(hub) = hub {
                payload.emit(hub);
            }
        },
        |url, bypass_hosts| {
            let cancel_rx = cancel_rx.clone();
            async move {
                super::downloader_http::download_with_progress_opt(
                    hub,
                    Some(state.downloads()),
                    super::DownloadRequest {
                        task_id: app_id,
                        download_url: &url,
                        bypass_proxy_hosts: &bypass_hosts,
                        asset_name: &asset.name,
                        expected_sha256: asset.sha256.as_deref(),
                        custom_download_dir,
                    },
                    Some(cancel_rx),
                    install_after_download,
                )
                .await
            }
        },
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

pub(crate) struct PreparedDownload {
    pub asset: ReleaseAsset,
    pub dest_path: std::path::PathBuf,
    pub actual_sha256: String,
}

/// 拉取应用详情（自动择包时绕过 TTL 做条件请求重验，防止回退到已知过期旧版）。
pub async fn fetch_detail_for_install(
    state: &dyn InstallerHost,
    clean_id: &str,
    explicit_asset_name: Option<&str>,
) -> Result<AppDetail, String> {
    state
        .resolve_detail(clean_id, explicit_asset_name.is_none())
        .await
}

/// 获取详情并结合布局亲和度择取待下载资产。
pub async fn select_download_asset_with_plan(
    state: &dyn InstallerHost,
    clean_id: &str,
    mode: InstallMode,
    layout: &InstalledLayout,
    explicit_asset_name: Option<&str>,
    host: TargetHost,
) -> Result<(AppDetail, ReleaseAsset), String> {
    let detail = fetch_detail_for_install(state, clean_id, explicit_asset_name).await?;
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

/// 仅下载择包的字符串错误兼容入口。
pub async fn select_download_asset(
    state: &dyn InstallerHost,
    app_id: &str,
    asset_name: Option<&str>,
    missing_asset_err: &str,
) -> Result<(AppDetail, ReleaseAsset), String> {
    select_download_asset_typed(state, app_id, asset_name, missing_asset_err)
        .await
        .map_err(String::from)
}

/// 仅下载允许显式选择其他平台的包；只有没指定文件时才按宿主择包。
async fn select_download_asset_typed(
    state: &dyn InstallerHost,
    app_id: &str,
    asset_name: Option<&str>,
    missing_asset_err: &str,
) -> AppResult<(AppDetail, ReleaseAsset)> {
    let clean_id = yezi_net::forge::canonical_app_id(app_id)
        .ok_or_else(|| format!("无法识别的应用标识: {}", app_id))?;
    let detail = fetch_detail_for_install(state, &clean_id, asset_name).await?;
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
) -> AppResult<PreparedDownload> {
    let (_, asset) =
        select_download_asset_typed(state, app_id, asset_name, missing_asset_err).await?;
    let custom_download_dir = resolve_download_dir(state);

    let (dest_path, actual_sha256) = download_asset_with_fallback(
        hub,
        state,
        app_id,
        &asset,
        custom_download_dir.as_deref(),
        false,
    )
    .await
    .map_err(into_app_error)?;

    Ok(PreparedDownload {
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
    let _lock = state.install_locks().try_acquire(app_id)?;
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
        verified,
    })
}

#[cfg(test)]
mod tests {
    use super::{check_unverified_asset_gate, download_asset_with_fallback_using};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use yezi_model::models::ReleaseAsset;
    use yezi_net::mirror::MirrorManager;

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

    struct SelectionHost {
        locks: crate::installer::InstallLockRegistry,
        releases: Vec<ReleaseAsset>,
        revalidations: Mutex<Vec<bool>>,
    }

    impl super::InstallerHost for SelectionHost {
        fn db(&self) -> Result<std::sync::MutexGuard<'_, yezi_db::Database>, String> {
            panic!("unexpected download directory lookup")
        }
        fn mirror(&self) -> &Mutex<MirrorManager> {
            panic!("unexpected download")
        }
        fn downloads(&self) -> &crate::installer::DownloadRegistry {
            panic!("unexpected download registration")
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
            Box<dyn std::future::Future<Output = Result<super::AppDetail, String>> + Send + 'a>,
        > {
            self.revalidations.lock().unwrap().push(revalidate);
            Box::pin(async move {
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
            super::download_asset_with_fallback(
                Some(&hub),
                &host,
                "owner/app",
                &asset,
                Some(dir.path()),
                install,
            )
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
        let result = crate::installer::with_download_attempt(
            Some(12),
            super::download_asset_with_fallback(
                Some(&hub),
                host.as_ref(),
                "owner/app",
                &asset,
                Some(dir.path()),
                true,
            ),
        )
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
            locks: Default::default(),
            releases: vec![local.clone(), other.clone()],
            revalidations: Mutex::default(),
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

    #[tokio::test]
    async fn tampered_verdict_survives_late_cancel_and_never_retries() {
        use super::DownloadFailure::{Failed, Tampered};
        let asset = mk_asset(
            "https://github.com/owner/repo/releases/download/v1/app.zip",
            Some("deadbeef"),
        );
        let resolved =
            MirrorManager::new().rewrite_installer_asset_url_resolved(&asset.download_url);
        for direct_fails in [false, true] {
            let mut attempts = 0;
            let res = download_asset_with_fallback_using(
                &resolved,
                "owner/repo",
                &asset,
                |_| assert!(direct_fails, "integrity failure must not trigger fallback"),
                |_, _| {
                    attempts += 1;
                    let err = if direct_fails && attempts == 1 {
                        Failed("timeout".into())
                    } else {
                        Tampered("SHA-256 mismatch".into())
                    };
                    std::future::ready(Err(err))
                },
            )
            .await;
            assert_eq!(attempts, if direct_fails { 2 } else { 1 });
            assert!(!super::apply_late_cancel(&res, true));
            assert!(matches!(&res, Err(Tampered(_))));
            let err = super::into_app_error(res.unwrap_err());
            assert!(!err.is_cancelled());
            assert!(err.to_string().contains("SHA-256 mismatch"));
        }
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
                        Err(super::DownloadFailure::Failed("connection reset".into()))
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
                    Err(super::DownloadFailure::Failed("direct timeout".into()))
                } else {
                    Err(super::DownloadFailure::Failed("mirror 502".into()))
                }
            },
        )
        .await
        .expect_err("both direct and fallback failures must return Err")
        .message();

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
                    Err(super::DownloadFailure::Failed("codeberg 503".into()))
                }
            },
        )
        .await
        .unwrap_err()
        .message();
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
                    Err(super::DownloadFailure::Failed("mirror failed".into()))
                }
            },
        )
        .await
        .unwrap_err()
        .message();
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
                    Err(super::DownloadFailure::Cancelled(format!(
                        "{} 下载已取消",
                        crate::installer::DOWNLOAD_CANCELLED_MARKER
                    )))
                }
            },
        )
        .await
        .unwrap_err()
        .message();

        assert!(err.starts_with(crate::installer::DOWNLOAD_CANCELLED_MARKER));
        assert_eq!(*calls.lock().unwrap(), 1);
    }
}
