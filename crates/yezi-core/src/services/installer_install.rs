use crate::installer::{InstallEngine, InstallFailure, InstallRequest};
use crate::models::{InstallDirPreview, InstallLocationAsset, InstallPlacement, InstalledApp};
use crate::{AppResult, AppState};

#[cfg(test)]
pub(crate) use crate::installer::engine::record_install_outcome;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CancellationStage {
    Download,
    Authorization,
    Installer,
}

/// Human-readable detail, without the transport-only approval fields. Typed gate
/// data continues to go exclusively through the separate approval path.
pub fn user_error_detail(error: &crate::AppError) -> String {
    yezi_net::log_support::installer_diagnostic(&error.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallerOperation {
    Download,
    Install,
    Update,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PackageCommandReport {
    pub kind: crate::AppErrorKind,
    pub operation: InstallerOperation,
    pub stage: &'static str,
    pub reason_code: &'static str,
    pub tool: String,
    pub exit_code: Option<i32>,
    pub diagnostic: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repair_details: Option<String>,
}

pub fn package_command_report(
    error: &crate::AppError,
    operation: InstallerOperation,
) -> Option<PackageCommandReport> {
    if let crate::AppError::DebRepairDetails { choice, .. } = error {
        return Some(PackageCommandReport {
            kind: error.kind(),
            operation,
            stage: "system_handoff",
            reason_code: "dependency_details",
            tool: "gnome-software".into(),
            exit_code: None,
            diagnostic: user_error_detail(error),
            message: user_error_detail(error),
            repair_details: Some(choice.clone()),
        });
    }
    let crate::AppError::PackageCommand {
        tool,
        exit_code,
        diagnostic,
    } = error
    else {
        return None;
    };
    Some(PackageCommandReport {
        kind: error.kind(),
        operation,
        stage: "system_handoff",
        reason_code: if *exit_code == Some(127) {
            "authorization_or_start"
        } else {
            "process_exit"
        },
        tool: tool.clone(),
        exit_code: *exit_code,
        diagnostic: yezi_net::log_support::installer_diagnostic(diagnostic),
        message: user_error_detail(error),
        repair_details: None,
    })
}

pub fn cancellation_stage(error: &crate::AppError) -> Option<CancellationStage> {
    match error {
        crate::AppError::AuthorizationCancelled => Some(CancellationStage::Authorization),
        crate::AppError::Cancelled(message)
            if message.starts_with(crate::installer::DOWNLOAD_CANCELLED_MARKER) =>
        {
            Some(CancellationStage::Download)
        }
        crate::AppError::Cancelled(_) => Some(CancellationStage::Installer),
        _ => None,
    }
}

/// 安装/更新应用核心服务（在本实例信号作用域内执行，确保 401 吊销与限流事件路由到所属运行时）。
/// 校验并规范化 `app_id`，空白的 `custom_install_dir` 视为未指定。
pub async fn install_app(state: &AppState, req: InstallRequest) -> AppResult<InstalledApp> {
    install_app_with_approval(state, req, None)
        .await
        .map_err(|failure| failure.error)
}

/// 首次请求只返回待确认的单次凭据；重试仍按原选择器独立规划。
pub async fn install_app_with_approval(
    state: &AppState,
    req: InstallRequest,
    approval: Option<String>,
) -> Result<InstalledApp, InstallFailure> {
    state
        .scope(async move {
            let app_id = super::require_app_id(&req.app_id).map_err(crate::AppError::from)?;
            let custom_install_dir = req.custom_install_dir.filter(|s| !s.trim().is_empty());
            let checked = req.release_target.clone();
            let updating = req.mode == crate::models::InstallMode::Update;
            // 堆上固定传输 Future，避免实例作用域、尝试编号和壳调度层反复搬移大状态。
            let result = Box::pin(InstallEngine::install_with_approval(
                state.events.as_ref(),
                state,
                InstallRequest {
                    app_id,
                    custom_install_dir,
                    ..req
                },
                approval,
            ))
            .await;
            if updating
                && result
                    .as_ref()
                    .is_err_and(|err| crate::installer::download::release_changed(&err.error))
            {
                if let (Some(target), Ok(db)) = (checked, state.db()) {
                    let _ = db.discard_checked_target(&target);
                }
            }
            result
        })
        .await
}

pub async fn install_app_attempt(
    state: &AppState,
    req: InstallRequest,
    approval: Option<String>,
    attempt_id: Option<u64>,
) -> Result<InstalledApp, InstallFailure> {
    crate::installer::with_download_attempt(
        attempt_id,
        install_app_with_approval(state, req, approval),
    )
    .await
}

/// 只读预览新装目录。当前资产不支持这种放置方式时返回 None。
pub fn preview_install_dir(
    state: &AppState,
    app_id: &str,
    placement: InstallPlacement,
    dir: Option<String>,
    asset: &InstallLocationAsset,
) -> AppResult<Option<InstallDirPreview>> {
    let id = super::require_app_id(app_id)?;
    let key = match placement {
        InstallPlacement::Portable => "portable_dir",
        InstallPlacement::Shared => "shared_dir",
    };
    let configured = if dir.is_none() {
        state.db()?.get_setting(key)?
    } else {
        None
    };
    let Some(path) = crate::installer::paths::preview_install_dir(
        &id,
        placement,
        dir.as_deref(),
        configured.as_deref(),
        asset,
    )?
    else {
        return Ok(None);
    };
    let path = path.to_string_lossy().into_owned();
    let home = crate::installer::paths::user_home_dir();
    let home = home.as_ref().map(|home| home.to_string_lossy());
    let short = yezi_model::path_utils::short_path(&path, home.as_deref());
    Ok(Some(InstallDirPreview { path, short }))
}

#[cfg(test)]
mod install_dir_tests {
    use super::*;

    #[tokio::test]
    async fn previews_follow_the_settings_until_another_directory_is_chosen() {
        let data = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let root = data.path().canonicalize().unwrap();
        #[cfg(not(unix))]
        let root = data.path().to_owned();
        let mut opts = crate::runtime::BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(root.clone());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = crate::runtime::CoreRuntime::bootstrap(opts).unwrap();
        let asset = InstallLocationAsset {
            name: "Godot.zip".into(),
            kind: "portable_zip".into(),
            os: "all".into(),
        };
        let preview = |placement, dir: Option<&std::path::Path>| {
            rt.installer()
                .preview_install_dir(
                    "Godotengine/Godot",
                    placement,
                    dir.map(|dir| dir.to_string_lossy().into_owned()),
                    &asset,
                )
                .map(|preview| preview.unwrap().path)
        };
        let text = |path: std::path::PathBuf| path.to_string_lossy().into_owned();

        let home_bin = crate::installer::paths::shared_dir(None);
        assert!(home_bin.ends_with(".local/bin"));
        for (key, dir) in [("portable_dir", "apps"), ("shared_dir", "bin")] {
            rt.settings()
                .save_setting(key, &text(root.join(dir)))
                .unwrap();
        }
        assert_eq!(
            preview(InstallPlacement::Portable, None).unwrap(),
            text(root.join("apps").join("godotengine-godot"))
        );
        assert_eq!(
            preview(InstallPlacement::Shared, None).unwrap(),
            text(root.join("bin"))
        );
        let other = root.join("other");
        assert_eq!(
            preview(InstallPlacement::Portable, Some(&other)).unwrap(),
            text(other.join("godotengine-godot"))
        );
        assert_eq!(
            preview(InstallPlacement::Shared, Some(&other)).unwrap(),
            text(other.clone())
        );
        assert!(preview(InstallPlacement::Shared, Some("bin".as_ref())).is_err());
        let at_home = crate::installer::paths::user_home_dir().unwrap().join("a");
        let shown = rt
            .installer()
            .preview_install_dir(
                "foo/cli",
                InstallPlacement::Portable,
                Some(text(at_home)),
                &asset,
            )
            .unwrap()
            .unwrap();
        assert_eq!(shown.short.replace('\\', "/"), "~/a/foo-cli");
        // Previewing never creates anything.
        assert!(!other.exists() && !root.join("apps").exists() && !root.join("bin").exists());
        let file = root.join("file");
        std::fs::write(&file, "occupied").unwrap();
        for placement in [InstallPlacement::Portable, InstallPlacement::Shared] {
            assert!(preview(placement, Some(&file)).is_err());
            assert!(preview(placement, Some(&file.join("missing"))).is_err());
            assert!(preview(placement, Some(&root.join("scoop/shims"))).is_err());
        }
    }
}

#[cfg(test)]
mod unverified_gate_tests {
    #[test]
    fn package_process_evidence_keeps_exit_code_while_scrubbing_transport_fields() {
        use super::*;
        let e = crate::AppError::PackageCommand {tool: "dpkg".into(), exit_code: Some(127),
            diagnostic: "vendor 1602; 取消纳管不会修复依赖\ninstall-approval:fixture-private\nBearer vendor-secret\n\x1b[31mwhy\x1b[0m".into()};
        let report = package_command_report(&e, InstallerOperation::Update).unwrap();
        assert_eq!(report.reason_code, "authorization_or_start");
        assert_eq!(report.stage, "system_handoff");
        assert_eq!(report.exit_code, Some(127));
        assert!(cancellation_stage(&e).is_none());
        for s in [&report.diagnostic, &report.message] {
            assert!(s.contains("1602") && s.contains("why"));
            assert!(
                !s.contains("fixture-private")
                    && !s.contains("vendor-secret")
                    && !s.contains('\x1b')
            );
        }
    }

    #[test]
    fn dependency_details_is_a_separate_exact_retry_choice_not_printed_as_text() {
        use super::{package_command_report, user_error_detail, InstallerOperation};
        let choice = format!("deb-repair-details:{}", "ab".repeat(32));
        let error = crate::AppError::DebRepairDetails {
            message: "View only".into(),
            choice: choice.clone(),
        };
        let report = package_command_report(&error, InstallerOperation::Update).unwrap();
        assert_eq!(report.reason_code, "dependency_details");
        assert_eq!(report.repair_details, Some(choice.clone()));
        assert!(!user_error_detail(&error).contains(&choice));
    }

    #[tokio::test]
    async fn install_app_returns_unverified_checksum_when_manifest_missing() {
        // The public facade reclassifies saved assets from their filenames.
        let platform = yezi_assets::TargetHost::current().os.as_str();
        let asset = format!("app-{platform}-portable.zip");
        let dir = tempfile::tempdir().unwrap();
        let mut opts = crate::runtime::BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = crate::runtime::CoreRuntime::bootstrap(opts).unwrap();

        let mut detail = crate::models::AppDetail {
            release_target: None,
            release: Some(crate::models::ReleaseRecord {
                apk_checksums: None,
                repo: "acme/unverified".into(),
                id: None,
                page: None,
                date: None,
                status: crate::models::ReleaseStatus::Available,
                asset_count: None,
                asset_ids: Default::default(),
            }),
            core: crate::models::AppCore {
                id: "acme/unverified".to_string(),
                name: "Unverified".to_string(),
                description_en: None,
                owner: "acme".to_string(),
                repo: "unverified".to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "Tool".to_string(),
                stars: 1,
                forks: 0,
                license: "MIT".to_string(),
                latest_version: "v1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec![yezi_assets::TargetHost::current().os.as_str().to_owned()],
                is_cataloged: Some(false),
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
            changelog: String::new(),
            readme_markdown: String::new(),
            readme_variants: None,
            releases: vec![crate::models::ReleaseAsset {
                upstream_id: None,
                name: asset.clone(),
                download_url: format!(
                    "https://github.com/owner/repo/releases/download/v1.0.0/{asset}"
                ),
                size_bytes: 20_000_000,
                sha256: None,
                os: yezi_assets::TargetHost::current().os.as_str().to_owned(),
                arch: yezi_assets::TargetHost::current().arch.as_str().to_owned(),
                kind: "portable_zip".to_string(),
                recommended: false,
                actions: None,
            }],
            cached_at: Some(crate::now_secs()),
            is_stale: None,
            is_private: false,
        };
        rt.state
            .db()
            .unwrap()
            .save_app_detail("acme/unverified", &detail)
            .unwrap();

        let mut request = crate::installer::InstallRequest {
            quick_install: false,
            release_target: None,
            app_id: "acme/unverified".to_string(),
            expected_version: None,
            expected_install_dir: None,
            asset_name: Some(asset.clone()),
            custom_install_dir: None,
            placement: crate::models::InstallPlacement::Portable,
            binding_token: None,
            allow_unverified: false,
            mode: crate::models::InstallMode::Install,
        };
        let err = rt
            .installer()
            .install_app(request.clone())
            .await
            .expect_err(
                "install_app must reject asset missing checksum when allow_unverified=false",
            );
        assert_eq!(
            err.kind(),
            crate::AppErrorKind::UnverifiedChecksum,
            "unexpected err: {err:?}"
        );
        assert!(err.is_unverified_checksum());
        assert!(matches!(
            err,
            crate::AppError::UnverifiedChecksum { ref app_id, ref asset_name }
                if app_id == "acme/unverified" && asset_name == &asset
        ));

        let denied = rt
            .installer()
            .install_app_attempt(request.clone(), None, Some(27))
            .await
            .unwrap_err();
        assert!(denied.error.is_unverified_checksum());
        let token = denied.approval.unwrap();
        assert_eq!(token.len(), 64);
        detail.releases[0].size_bytes += 1;
        detail.releases[0].download_url = "fixture:replaced".into();
        rt.state
            .db()
            .unwrap()
            .save_app_detail("acme/unverified", &detail)
            .unwrap();
        request.allow_unverified = true;
        let stale = rt
            .installer()
            .install_app_with_approval(request.clone(), Some(token))
            .await
            .unwrap_err();
        assert!(matches!(stale.error, crate::AppError::ReleaseChanged));
        assert!(stale.approval.is_none());
        assert!(matches!(
            rt.installer().install_app(request).await,
            Err(crate::AppError::InvalidInput(_))
        ));
        assert!(rt.state.downloads.snapshot().is_empty());

        // A new download-only command must own both the cached file verdict and
        // its snapshot without inheriting the denied install's attempt.
        let id = "acme/unverified";
        detail.releases[0].sha256 =
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into());
        std::fs::write(dir.path().join(format!("acmeunverified_{asset}")), b"abc").unwrap();
        {
            let db = rt.state.db().unwrap();
            db.set_setting("download_dir", dir.path().to_str().unwrap())
                .unwrap();
            db.save_app_detail(id, &detail).unwrap();
        }
        let file = rt
            .installer()
            .download_asset_attempt(id, Some(&asset), Some(28))
            .await
            .unwrap();
        assert!(file.verified);
        assert_eq!(rt.installer().downloads_snapshot()[0].attempt_id, Some(28));
        assert!(!rt
            .installer()
            .cancel_download_attempt(id, Some(27))
            .unwrap());
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
    }
}
