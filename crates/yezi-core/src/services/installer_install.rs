use super::resolve_uninstaller_command;
use crate::events::EventHub;
use crate::models::InstalledApp;
use crate::{AppResult, AppState};

/// 无官方 SHA-256 校验清单时的安装门禁：默认拒绝并返回 [`crate::AppError::UnverifiedChecksum`]，
/// 仅在用户显式确认（`allow_unverified == Some(true)`）后放行。
pub(crate) fn check_unverified_asset_gate(
    app_id: &str,
    asset: &crate::models::ReleaseAsset,
    allow_unverified: Option<bool>,
) -> AppResult<()> {
    let has_checksum = asset
        .sha256
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_checksum && allow_unverified != Some(true) {
        return Err(crate::AppError::unverified_checksum(app_id, &asset.name));
    }
    Ok(())
}

/// 经包管理器原地升级 Node 全局包并回写记录（与资产安装同口径记录 `install start/done/failed`）。
async fn upgrade_node_pm_app(state: &AppState, existing: &InstalledApp) -> AppResult<InstalledApp> {
    let started = std::time::Instant::now();
    let trace = crate::z_log::new_trace_id();
    let kind = existing.install_method.as_str();
    let mut start_ev = crate::z_log::WideEvent::new("installer", "install start");
    start_ev
        .field("id", &existing.app_id)
        .field("kind", kind)
        .field("t", &trace);
    start_ev.info();

    let result = match crate::installer::node_pm::upgrade_managed(existing).await {
        Ok(updated) => {
            let db = state.db()?;
            crate::installer::managed::record_installed(&db, &updated)
                .map(|_| updated)
                .map_err(|e| e.to_string())
        }
        Err(e) => Err(e),
    };

    match &result {
        Ok(_) => {
            let mut ev =
                crate::z_log::WideEvent::new("installer", "install done").with_started(started);
            ev.field("id", &existing.app_id)
                .field("kind", kind)
                .field("t", &trace);
            ev.info();
        }
        Err(e) => {
            let mut ev =
                crate::z_log::WideEvent::new("installer", "install failed").with_started(started);
            ev.field("id", &existing.app_id)
                .field("kind", kind)
                .field("reason", crate::log_support::short_reason(e))
                .field("t", &trace);
            ev.error();
        }
    }
    Ok(result?)
}

/// 安装应用核心服务（在本实例信号作用域内执行，确保 401 吊销与限流事件路由到所属运行时）。
pub async fn install_app(
    hub: &EventHub,
    state: &AppState,
    app_id: String,
    asset_name: Option<String>,
    custom_install_dir: Option<std::path::PathBuf>,
    allow_unverified: Option<bool>,
) -> AppResult<InstalledApp> {
    state
        .scope(install_app_inner(
            hub,
            state,
            app_id,
            asset_name,
            custom_install_dir,
            allow_unverified,
        ))
        .await
}

/// 将安装阶段结果写回 [`crate::installer::DownloadRegistry`] 终态，避免快照永久停留在 `installing`。
/// 成功按资产是否带 SHA-256 记为 `verified` / `completed_unverified`，失败记为 `error`。
pub(crate) fn record_install_outcome<T, E: std::fmt::Display>(
    state: &AppState,
    app_id: &str,
    file_name: &str,
    checksum_verified: bool,
    outcome: &Result<T, E>,
) {
    let (state_str, message) = match outcome {
        Ok(_) if checksum_verified => ("verified", "安装完成".to_string()),
        Ok(_) => ("completed_unverified", "安装完成".to_string()),
        Err(e) => ("error", crate::log_support::short_reason(&e.to_string())),
    };
    state
        .downloads
        .record_progress(&crate::models::DownloadProgressPayload {
            task_id: app_id.to_string(),
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bytes_per_sec: 0,
            state: state_str.to_string(),
            message: Some(message),
            file_name: Some(file_name.to_string()),
        });
}

async fn install_app_inner(
    hub: &EventHub,
    state: &AppState,
    app_id: String,
    asset_name: Option<String>,
    custom_install_dir: Option<std::path::PathBuf>,
    allow_unverified: Option<bool>,
) -> AppResult<InstalledApp> {
    // 归一化入站 app_id（支持 URL/前缀形态），未知标识直接拒绝。
    let app_id = super::require_app_id(&app_id)?;

    // Node 全局包管理器原地升级分流：不下载 GitHub 资产，不触发无 SHA-256 校验弹窗。
    if asset_name.is_none() {
        let existing_node_pm = {
            let db = state.db()?;
            db.get_installed_app(&app_id)
                .map_err(|e| e.to_string())?
                .filter(|app| crate::scanner::NodePm::from_method(&app.install_method).is_some())
        };
        if let Some(existing) = existing_node_pm {
            return upgrade_node_pm_app(state, &existing).await;
        }
    }

    // 读取用户配置（绿色便携根路径）
    let custom_portable_dir = {
        if let Ok(db) = state.db() {
            db.get_setting("portable_dir").ok().flatten().and_then(|s| {
                let t = s.trim().to_string();
                if !t.is_empty() {
                    Some(t)
                } else {
                    None
                }
            })
        } else {
            None
        }
    };

    // 先择取资产并执行校验门禁，再下载落盘。
    let (detail, asset) = super::installer_download::select_download_asset(
        state,
        &app_id,
        asset_name.as_deref(),
        "该 Release 未提供匹配当前操作系统的安装包资产",
    )
    .await?;

    // 默认拒绝无 SHA-256 校验清单的资产，仅在用户显式确认（allow_unverified）后放行。
    check_unverified_asset_gate(&app_id, &asset, allow_unverified)?;

    // 3. 经用户配置镜像加速下载 + SHA-256 完整性强校验（与仅下载共用通道）
    let custom_download_dir = super::installer_download::resolve_download_dir(state);
    let (dest_path, actual_sha256) = super::installer_download::download_asset_with_fallback(
        hub,
        state,
        &app_id,
        &asset,
        custom_download_dir.as_deref(),
    )
    .await?;

    // 4. 通知前端进入不可取消的安装/解压阶段，并调用原生安装器或解压便携版
    let installing_payload = crate::models::DownloadProgressPayload {
        task_id: app_id.clone(),
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        state: "installing".to_string(),
        message: Some("正在安装...".to_string()),
        file_name: Some(asset.name.clone()),
    };
    state.downloads.record_progress(&installing_payload);
    installing_payload.emit(hub);
    let checksum_verified = asset
        .sha256
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let outcome = async {
        let (kind, _, _) = crate::release_assets::classify_asset(&asset.name);
        let custom_install_dir_str = custom_install_dir
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|s| !s.trim().is_empty());
        let effective_portable_dir = custom_install_dir_str.or(custom_portable_dir);
        // 平台跳过等非成功结果映射为 Err 中断，避免写入已安装记录。
        let _install_note = crate::installer::executor::execute_installation_with_name(
            &dest_path,
            &kind,
            &detail.core.id,
            Some(&detail.core.name),
            effective_portable_dir.as_deref(),
        )
        .await?
        .into_result()?;

        // 智能解析真实安装路径，避免存入临时安装包路径（注册表 / 跨盘符探测在阻塞线程池执行）
        let (core_id, core_name, core_repo) = (
            detail.core.id.clone(),
            detail.core.name.clone(),
            detail.core.repo.clone(),
        );
        let mut real_install_path = {
            let (id, name, repo, binary_file_name) = (
                core_id.clone(),
                core_name.clone(),
                core_repo.clone(),
                // 与安装器同源：便携二进制按落盘文件名清洗，避免与 `asset.name` 不一致。
                dest_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| asset.name.clone()),
            );
            let kind = kind.clone();
            let portable_dir = effective_portable_dir.clone();
            crate::installer::run_blocking(move || match kind {
                crate::installer::AssetKind::PortableBinary => {
                    let app_dir =
                        crate::installer::dirs_or_fallback_with_base(&id, portable_dir.as_deref());
                    let bin_name = crate::installer::executor::portable::clean_portable_binary_name(
                        &binary_file_name,
                    );
                    let target = app_dir.join(bin_name);
                    if target.is_file() {
                        target.to_string_lossy().to_string()
                    } else {
                        crate::scanner::AppScanner::resolve_executable_path(
                            Some(&app_dir.to_string_lossy()),
                            None,
                            &repo,
                        )
                        .unwrap_or_else(|| app_dir.to_string_lossy().to_string())
                    }
                }
                crate::installer::AssetKind::PortableZip
                | crate::installer::AssetKind::PortableTarball => {
                    let app_dir =
                        crate::installer::dirs_or_fallback_with_base(&id, portable_dir.as_deref());
                    crate::scanner::AppScanner::resolve_executable_path(
                        Some(&app_dir.to_string_lossy()),
                        None,
                        &repo,
                    )
                    .unwrap_or_else(|| app_dir.to_string_lossy().to_string())
                }
                _ => {
                    crate::scanner::AppScanner::resolve_installed_app_path(&name, &id, Some(&repo))
                        .unwrap_or_default()
                }
            })
            .await?
        };

        // 针对外部向导安装，若未立即捕获路径，进行短暂重试嗅探 (最多 5 次，每次 500ms)
        if real_install_path.is_empty() && !kind.is_portable() {
            for _ in 0..5 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                let (id, name, repo) = (core_id.clone(), core_name.clone(), core_repo.clone());
                let found = crate::installer::run_blocking(move || {
                    crate::scanner::AppScanner::resolve_installed_app_path(&name, &id, Some(&repo))
                })
                .await?;
                if let Some(p) = found {
                    real_install_path = p;
                    break;
                }
            }
        }

        // Linux 系统包回填：按包管理器文件列表（dpkg/rpm）、desktop Exec 与 PATH 顺序定位主程序。
        #[cfg(target_os = "linux")]
        {
            let is_sys_pkg = matches!(
                kind,
                crate::installer::AssetKind::Deb | crate::installer::AssetKind::Rpm
            );
            if real_install_path.is_empty() && is_sys_pkg {
                let catalog_ids = state
                    .catalog
                    .get_catalog_item(&detail.core.id)
                    .map(|cat| cat.get_native_identifiers())
                    .unwrap_or_default();
                let (pkg_names, bin_names) = crate::scanner::AppScanner::linux_candidate_names(
                    &catalog_ids,
                    &[
                        detail.core.repo.clone(),
                        detail.core.id.clone(),
                        detail.core.name.clone(),
                    ],
                );
                // 系统包回填：先包管理器列表（deb/rpm 按 kind 分流），再 desktop Exec，最后 PATH/which。
                let sys_found = match kind {
                    crate::installer::AssetKind::Rpm => {
                        crate::installer::executor::linux::resolve_rpm_installed_path(
                            &pkg_names, &bin_names,
                        )
                    }
                    _ => crate::installer::executor::linux::resolve_deb_installed_path(
                        &pkg_names, &bin_names,
                    ),
                };
                if let Some(found) = sys_found.or_else(|| {
                    crate::installer::paths::linux_binary_candidates(&bin_names)
                        .into_iter()
                        .next()
                }) {
                    real_install_path = found;
                }
            }
        }

        let resolved_uninst = {
            let (id, name, path) = (core_id, core_name, real_install_path.clone());
            crate::installer::run_blocking(move || {
                resolve_uninstaller_command(&name, &id, &path, None)
            })
            .await?
        };

        let installed_app = InstalledApp {
            app_id: detail.core.id.clone(),
            app_name: detail.core.name.clone(),
            version: detail.core.latest_version.clone(),
            version_source: crate::models::VersionSource::Auto,
            installed_at: crate::now_secs(),
            install_method: asset.kind.clone(),
            install_path: real_install_path,
            asset_name: asset.name.clone(),
            asset_sha256: actual_sha256,
            uninstall_command: resolved_uninst,
            icon: Some(detail.core.icon.clone()),
            icon_bg: Some(detail.core.icon_bg.clone()),
        };

        {
            let db = state.db()?;
            crate::installer::managed::record_installed(&db, &installed_app)
                .map_err(|e| e.to_string())?;
        }

        Ok::<InstalledApp, crate::AppError>(installed_app)
    }
    .await;
    record_install_outcome(state, &app_id, &asset.name, checksum_verified, &outcome);
    outcome
}

#[cfg(test)]
mod unverified_gate_tests {
    use super::check_unverified_asset_gate;
    use crate::models::ReleaseAsset;

    fn mk_asset(sha256: Option<&str>) -> ReleaseAsset {
        ReleaseAsset {
            name: "app-setup.exe".to_string(),
            download_url: "https://github.com/owner/repo/releases/download/v1.0.0/app-setup.exe"
                .to_string(),
            size_bytes: 1024,
            sha256: sha256.map(str::to_string),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            kind: "setup_exe".to_string(),
            recommended: false,
        }
    }

    #[test]
    fn unverified_asset_is_blocked_unless_explicitly_allowed() {
        let no_sha = mk_asset(None);
        let err_none = check_unverified_asset_gate("owner/repo", &no_sha, None)
            .expect_err("missing sha256 with allow_unverified=None must be rejected");
        assert_eq!(err_none.kind(), crate::AppErrorKind::UnverifiedChecksum);
        assert!(err_none.is_unverified_checksum());
        assert!(err_none
            .to_string()
            .starts_with("unverified-asset-required:"));

        let err_false = check_unverified_asset_gate("owner/repo", &no_sha, Some(false))
            .expect_err("missing sha256 with allow_unverified=Some(false) must be rejected");
        assert_eq!(err_false.kind(), crate::AppErrorKind::UnverifiedChecksum);

        let blank_sha = mk_asset(Some("   "));
        let err_blank = check_unverified_asset_gate("owner/repo", &blank_sha, None).unwrap_err();
        assert_eq!(err_blank.kind(), crate::AppErrorKind::UnverifiedChecksum);

        // 用户显式确认 allow_unverified=Some(true) 时放行
        assert!(check_unverified_asset_gate("owner/repo", &no_sha, Some(true)).is_ok());
        assert!(check_unverified_asset_gate("owner/repo", &blank_sha, Some(true)).is_ok());
    }

    #[test]
    fn verified_asset_passes_regardless_of_allow_unverified() {
        let with_sha = mk_asset(Some(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ));
        assert!(check_unverified_asset_gate("owner/repo", &with_sha, None).is_ok());
        assert!(check_unverified_asset_gate("owner/repo", &with_sha, Some(false)).is_ok());
        assert!(check_unverified_asset_gate("owner/repo", &with_sha, Some(true)).is_ok());
    }

    #[tokio::test]
    async fn install_app_returns_unverified_checksum_when_manifest_missing() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = crate::runtime::BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = crate::runtime::CoreRuntime::bootstrap(opts).unwrap();

        let detail = crate::models::AppDetail {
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
                platforms: vec!["windows".to_string()],
                is_cataloged: Some(false),
                source: None,
                status: None,
                added_at: None,
                alternatives: Vec::new(),
            },
            changelog: String::new(),
            readme_markdown: String::new(),
            readme_variants: None,
            releases: vec![{
                let mut a = mk_asset(None);
                a.size_bytes = 20_000_000;
                a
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

        let err = rt
            .installer()
            .install_app("acme/unverified", Some("app-setup.exe"), None, false)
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
                if app_id == "acme/unverified" && asset_name == "app-setup.exe"
        ));
    }
}
