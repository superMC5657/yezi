use super::approval::{stale_approval, Approvals, Attempt, InstallFailure, Selection};
use super::download;
use super::inplace;
use super::managed;
use super::paths;
use super::pe_sniff;
use super::plan::{self, InstallPlan, InstallStrategy, InstalledLayout, LayoutProbeContext};
use super::platform;
use super::portable::{self, clean_portable_binary_name, ShortcutPolicy, DEFAULT_EXTRACT_LIMITS};
use super::uninstall;
use super::InstallerHost;
use super::{AssetKind, InstallMode, InstallScope};
use crate::AppResult;
use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use yezi_assets::{DetectedOs, TargetHost};
use yezi_model::models::{DownloadProgressPayload, DownloadState, InstalledApp, VersionSource};
use yezi_net::events::DownloadProgressEventExt;
use yezi_net::events::EventHub;

/// 基于规范小写 `app_id` 的并发互斥锁注册表，防止同一应用安装/更新/卸载并发踩踏。
#[derive(Default)]
pub struct InstallLockRegistry {
    approvals: Approvals,
    active: Arc<Mutex<HashSet<String>>>,
}

pub struct InstallLockGuard {
    key: String,
    active: Arc<Mutex<HashSet<String>>>,
}

impl Drop for InstallLockGuard {
    fn drop(&mut self) {
        let mut set = self.active.lock().unwrap_or_else(|p| p.into_inner());
        set.remove(&self.key);
    }
}

impl InstallLockRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_acquire(&self, app_id: &str) -> Result<InstallLockGuard, String> {
        let key = yezi_net::forge::coord::canonical_lookup_id(app_id);
        let mut set = self.active.lock().unwrap_or_else(|p| p.into_inner());
        if !set.insert(key.clone()) {
            return Err("该应用正在执行安装、更新或卸载操作，请稍后再试".to_string());
        }
        Ok(InstallLockGuard {
            key,
            active: Arc::clone(&self.active),
        })
    }
}

/// 统一安装/更新请求（`InstallerFacade::install_app` 的唯一入参）。
///
/// `asset_name` 为空时由规划器自动选包；`custom_install_dir` 仅作用于新装便携目录；
/// `allow_unverified` 为 `true` 时必须通过 `install_app_with_approval` 提交本次确认。
#[derive(Debug, Clone, Default)]
pub struct InstallRequest {
    pub app_id: String,
    pub asset_name: Option<String>,
    pub custom_install_dir: Option<String>,
    pub allow_unverified: bool,
    pub mode: InstallMode,
}

/// 外部安装器执行入口（MSI / SetupExe / MSIX / DMG / PKG / deb / rpm），
/// 以函数指针注入使引擎全链路测试无需真正拉起系统安装程序。
pub type ExternalInstallerRunner =
    for<'a> fn(
        &'a Path,
        &'a AssetKind,
        &'a str,
    ) -> Pin<Box<dyn Future<Output = AppResult<()>> + Send + 'a>>;

/// 引擎运行环境：目标宿主平台与外部安装器执行入口。
#[derive(Clone, Copy)]
pub struct EngineEnv {
    pub host: TargetHost,
    pub run_external_installer: ExternalInstallerRunner,
}

impl From<TargetHost> for EngineEnv {
    fn from(host: TargetHost) -> Self {
        Self {
            host,
            run_external_installer: |path, kind, app_id| {
                Box::pin(run_external_installer(path, kind, app_id))
            },
        }
    }
}

/// 将安装阶段结果写回 [`crate::installer::DownloadRegistry`] 终态，避免快照永久停留在 `installing`。
/// 成功按资产是否带 SHA-256 记为 `verified` / `completed_unverified`，取消记为 `cancelled`，失败记为 `error`。
pub fn record_install_outcome<T>(
    state: &dyn InstallerHost,
    app_id: &str,
    file_name: &str,
    checksum_verified: bool,
    outcome: &AppResult<T>,
) {
    let (state_val, message) = match outcome {
        Ok(_) if checksum_verified => (DownloadState::Verified, "安装完成".to_string()),
        Ok(_) => (DownloadState::CompletedUnverified, "安装完成".to_string()),
        Err(e) if e.is_cancelled() => (DownloadState::Cancelled, "安装已取消".to_string()),
        Err(e) => (
            DownloadState::Error,
            yezi_net::log_support::short_reason(&e.to_string()),
        ),
    };
    state.downloads().record_progress(&DownloadProgressPayload {
        attempt_id: super::downloader_http::attempt_id(),
        task_id: app_id.to_string(),
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        state: state_val,
        message: Some(message),
        file_name: Some(file_name.to_string()),
    });
}

pub struct InstallEngine;

impl InstallEngine {
    pub async fn install_or_update(
        hub: &EventHub,
        state: &dyn InstallerHost,
        req: InstallRequest,
    ) -> AppResult<InstalledApp> {
        Self::install_or_update_with_env(Some(hub), state, req, TargetHost::current()).await
    }

    pub async fn uninstall(state: &dyn InstallerHost, app_id: &str) -> AppResult<bool> {
        let _lock = state.install_locks().try_acquire(app_id)?;
        state.install_locks().approvals.invalidate(app_id);
        let started = std::time::Instant::now();
        let trace = yezi_net::z_log::new_trace_id();
        let mut start_ev = yezi_net::z_log::WideEvent::new("installer", "uninstall start");
        start_ev.field("id", app_id).field("t", &trace);
        start_ev.info();

        let res = uninstall::uninstall_app_by_scope(state, app_id).await;
        match &res {
            Ok((_, method)) => {
                let mut ev = yezi_net::z_log::WideEvent::new("installer", "uninstall done")
                    .with_started(started);
                ev.field("id", app_id)
                    .field("t", &trace)
                    .dev("method", method);
                ev.info();
            }
            Err(e) => {
                let mut ev = yezi_net::z_log::WideEvent::new("installer", "uninstall failed")
                    .with_started(started);
                ev.field("id", app_id)
                    .field(
                        "reason",
                        yezi_net::log_support::short_reason(&e.to_string()),
                    )
                    .field("t", &trace);
                ev.error();
            }
        }
        res.map(|(hit, _)| hit)
    }

    /// 核心编排实现（注入可选 `EventHub` 与 [`EngineEnv`]，供全链路集成回归测试直接驱动）。
    pub async fn install_or_update_with_env(
        hub: Option<&EventHub>,
        state: &dyn InstallerHost,
        req: InstallRequest,
        env: impl Into<EngineEnv>,
    ) -> AppResult<InstalledApp> {
        Self::run(hub, state, req, env.into(), None)
            .await
            .map_err(|failure| failure.error)
    }

    pub async fn install_with_approval(
        hub: &EventHub,
        state: &dyn InstallerHost,
        req: InstallRequest,
        approval: Option<String>,
    ) -> Result<InstalledApp, InstallFailure> {
        Self::run(
            Some(hub),
            state,
            req,
            TargetHost::current().into(),
            approval,
        )
        .await
    }

    async fn run(
        hub: Option<&EventHub>,
        state: &dyn InstallerHost,
        req: InstallRequest,
        env: EngineEnv,
        approval: Option<String>,
    ) -> Result<InstalledApp, InstallFailure> {
        let locks = state.install_locks();
        let _lock = locks
            .try_acquire(&req.app_id)
            .map_err(crate::AppError::from)?;
        let mut attempt = locks.approvals.begin(&req, approval.as_deref())?;
        let started = std::time::Instant::now();
        let trace = yezi_net::z_log::new_trace_id();
        let mut start_ev = yezi_net::z_log::WideEvent::new("installer", "install start");
        start_ev.field("id", &req.app_id).field("t", &trace);
        start_ev.info();

        let res = Self::install_or_update_inner(hub, state, &req, env, &mut attempt).await;
        match &res {
            Ok(installed) => {
                let mut ev = yezi_net::z_log::WideEvent::new("installer", "install done")
                    .with_started(started);
                ev.field("id", &installed.app_id)
                    .field("kind", &installed.install_method)
                    .field(
                        "scope",
                        installed
                            .install_scope
                            .map(InstallScope::as_str)
                            .unwrap_or(""),
                    )
                    .field("t", &trace);
                ev.info();
            }
            Err(e) if e.is_cancelled() => {
                let mut ev = yezi_net::z_log::WideEvent::new("installer", "install cancelled")
                    .with_started(started);
                ev.field("id", &req.app_id).field("t", &trace).dev(
                    "reason",
                    yezi_net::log_support::short_reason(&e.to_string()),
                );
                ev.info();
            }
            Err(e) => {
                let mut ev = yezi_net::z_log::WideEvent::new("installer", "install failed")
                    .with_started(started);
                ev.field("id", &req.app_id)
                    .field(
                        "reason",
                        yezi_net::log_support::short_reason(&e.to_string()),
                    )
                    .field("t", &trace);
                ev.error();
            }
        }
        res.map_err(|error| InstallFailure {
            error,
            approval: attempt.offered,
        })
    }

    async fn install_or_update_inner(
        hub: Option<&EventHub>,
        state: &dyn InstallerHost,
        req: &InstallRequest,
        env: EngineEnv,
        attempt: &mut Attempt,
    ) -> AppResult<InstalledApp> {
        let host = env.host;
        let (existing, custom_portable_dir, custom_scan_dirs) = {
            let db = state.db()?;
            let existing = db
                .get_installed_app(&req.app_id)
                .map_err(|e| e.to_string())?;
            // 旧更新入口不能把已卸载/已隐藏的受管软件降为新装，绕过原包管理器。
            if req.mode == InstallMode::Update && existing.is_none() {
                return Err("应用已不在已安装列表，请刷新后重试".into());
            }
            let portable_dir = db.get_setting("portable_dir").ok().flatten().and_then(|s| {
                let t = s.trim().to_string();
                (!t.is_empty()).then_some(t)
            });
            let scan_raw = db
                .get_setting("custom_scan_dirs")
                .ok()
                .flatten()
                .unwrap_or_default();
            let scan_dirs: Vec<PathBuf> = yezi_scanner::scan_dirs::parse_stored(Some(&scan_raw))
                .into_iter()
                .map(|s| paths::expand_env_path(&s))
                .collect();
            (existing, portable_dir, scan_dirs)
        };

        let effective_mode = plan::resolve_effective_mode(
            req.mode,
            existing.is_some(),
            req.custom_install_dir.is_some(),
            req.asset_name.is_some(),
        );

        let existing_layout = if let Some(ref ex) = existing {
            let mut ctx = LayoutProbeContext::from_settings(
                &req.app_id,
                &ex.app_name,
                ex.app_id.rsplit('/').next().unwrap_or(&ex.app_id),
                custom_portable_dir.as_deref(),
                custom_scan_dirs,
            );
            ctx.host = host;
            let ex_cloned = ex.clone();
            super::run_blocking(move || {
                if ex_cloned
                    .install_method
                    .trim()
                    .eq_ignore_ascii_case("system_import")
                    && ex_cloned
                        .uninstall_command
                        .as_deref()
                        .is_none_or(|s| s.trim().is_empty())
                {
                    ctx.system_import_owner =
                        paths::probe_system_package_ownership(&ex_cloned.install_path);
                }
                plan::inspect_existing_layout(&ex_cloned, &ctx)
            })
            .await?
        } else {
            InstalledLayout::None
        };

        // 早期分流（零网络）：Node 全局包原地升级 & 外部包管理器安全拦截
        if let Some(early_plan) = plan::pre_download_plan(
            &req.app_id,
            effective_mode,
            &existing_layout,
            req.custom_install_dir.is_some(),
            req.asset_name.is_some(),
        )
        .map_err(|e| e.to_user_message())?
        {
            // 资产确认不能转为执行外部包管理器。
            if req.allow_unverified {
                return Err(stale_approval());
            }
            if matches!(early_plan.strategy, InstallStrategy::NodePmUpgrade) {
                let Some(ref ex) = existing else {
                    return Err(crate::AppError::new("缺少既有 Node 全局包记录"));
                };
                let mut updated = super::node_pm::upgrade_managed(ex).await?;
                updated.install_scope = Some(early_plan.target_scope);
                let db = state.db()?;
                managed::record_installed(&db, &updated).map_err(|e| e.to_string())?;
                return Ok(updated);
            }
        }

        // 选包（含更新资产亲和与 Fail-Closed 格式检查）
        let (detail, asset) = download::select_download_asset_with_plan(
            state,
            &req.app_id,
            effective_mode,
            &existing_layout,
            req.asset_name.as_deref(),
            host,
        )
        .await?;

        let custom_download_dir = download::resolve_download_dir(state);
        attempt.check(
            &state.install_locks().approvals,
            req,
            Selection {
                detail_id: &detail.core.id,
                version: &detail.core.latest_version,
                asset: &asset,
                mode: effective_mode,
                layout: &existing_layout,
                portable_dir: custom_portable_dir.as_deref(),
                download_dir: custom_download_dir.as_deref(),
            },
        )?;
        let (dest_path, actual_sha256) = download::download_asset_with_fallback(
            hub,
            state,
            &req.app_id,
            &asset,
            custom_download_dir.as_deref(),
            true,
        )
        .await
        .map_err(download::into_app_error)?;

        let checksum_verified = asset
            .sha256
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());

        // 下载完成后的每一步（嗅探、规划、执行、落库）失败都必须把注册表快照写成终态 `error`，
        // 否则快照会停留在下载器写下的 `verified` / `completed_unverified`。
        let outcome = Self::install_downloaded(
            hub,
            state,
            req,
            env,
            DownloadedAsset {
                detail: &detail,
                asset: &asset,
                dest_path: &dest_path,
                actual_sha256,
            },
            PlanContext {
                effective_mode,
                existing: existing.as_ref(),
                existing_layout: &existing_layout,
                portable_dir: custom_portable_dir.as_deref(),
            },
        )
        .await;
        record_install_outcome(state, &req.app_id, &asset.name, checksum_verified, &outcome);
        outcome
    }

    /// 下载完成后的安装阶段：PE 嗅探 → 构建规划 → 执行策略 → 落库。
    async fn install_downloaded(
        hub: Option<&EventHub>,
        state: &dyn InstallerHost,
        req: &InstallRequest,
        env: EngineEnv,
        downloaded: DownloadedAsset<'_>,
        ctx: PlanContext<'_>,
    ) -> AppResult<InstalledApp> {
        let host = env.host;
        let DownloadedAsset {
            detail,
            asset,
            dest_path,
            actual_sha256,
        } = downloaded;
        let PlanContext {
            effective_mode,
            existing,
            existing_layout,
            portable_dir,
        } = ctx;

        // Windows .exe 下载后执行 PE 签名与 CUI 子系统嗅探
        let exe_disposition = if host.os == DetectedOs::Windows
            && dest_path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            let path_for_sniff = dest_path.to_path_buf();
            let raw_kind = AssetKind::from_str_opt(&asset.kind).unwrap_or(AssetKind::SetupExe);
            let fname = asset.name.clone();
            let inspection =
                super::run_blocking(move || pe_sniff::inspect_exe_file(&path_for_sniff)).await?;
            Some(plan::resolve_exe_disposition(
                &fname,
                &raw_kind,
                &inspection,
                effective_mode,
                existing_layout,
            ))
        } else {
            None
        };

        let mac_default_dir: Option<PathBuf> = if host.os == DetectedOs::MacOS {
            #[cfg(target_os = "macos")]
            {
                Some(platform::macos::default_fresh_macos_apps_dir())
            }
            #[cfg(not(target_os = "macos"))]
            {
                None
            }
        } else {
            None
        };

        let install_plan = plan::build_install_plan(plan::PlanInput {
            app_id: &detail.core.id,
            mode: effective_mode,
            layout: existing_layout,
            asset,
            exe_disposition,
            host,
            custom_install_dir: req.custom_install_dir.as_deref(),
            portable_dir,
            default_macos_apps_dir: mac_default_dir.as_deref(),
            explicit_asset_selected: req.asset_name.is_some(),
        })
        .map_err(|e| e.to_user_message())?;

        let installing_payload = DownloadProgressPayload {
            attempt_id: super::downloader_http::attempt_id(),
            task_id: req.app_id.clone(),
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bytes_per_sec: 0,
            state: DownloadState::Installing,
            message: Some(installing_status_message(&install_plan).to_string()),
            file_name: Some(asset.name.clone()),
        };
        state.downloads().record_progress(&installing_payload);
        if let Some(hub) = hub {
            installing_payload.emit(hub);
        }

        let before_static_ver = match (existing, &install_plan.strategy) {
            (
                Some(ex),
                InstallStrategy::ExternalInstaller {
                    kind,
                    verify_static_version: true,
                    ..
                },
            ) if ex.version_source == VersionSource::Auto && !ex.version.trim().is_empty() => {
                let path = ex.install_path.clone();
                let pkg_names = linux_package_candidates(
                    state,
                    &detail.core.id,
                    &detail.core.repo,
                    &detail.core.name,
                );
                let kind_c = kind.clone();
                super::run_blocking(move || {
                    read_static_version_for_app(&path, Some(&kind_c), &pkg_names)
                })
                .await
                .ok()
                .flatten()
            }
            _ => None,
        };

        let exec_res = Self::execute_plan(
            state,
            env,
            detail,
            asset,
            dest_path,
            &install_plan,
            existing,
            before_static_ver.as_deref(),
            req.custom_install_dir.as_deref(),
        )
        .await?;

        let final_scope = exec_res.override_scope.unwrap_or(install_plan.target_scope);
        let uninstall_command = if final_scope == InstallScope::ExternalInplace {
            existing.and_then(|ex| ex.uninstall_command.clone())
        } else if final_scope == InstallScope::YeziPortable || final_scope == InstallScope::MacosApp
        {
            None
        } else {
            let (id, name, path, prev_cmd) = (
                detail.core.id.clone(),
                detail.core.name.clone(),
                exec_res.install_path.clone(),
                existing.and_then(|e| e.uninstall_command.clone()),
            );
            super::run_blocking(move || {
                paths::resolve_uninstaller_command(&name, &id, &path, prev_cmd.as_deref())
            })
            .await?
        };

        let installed_app = InstalledApp {
            app_id: detail.core.id.clone(),
            app_name: detail.core.name.clone(),
            version: exec_res
                .override_version
                .unwrap_or_else(|| detail.core.latest_version.clone()),
            version_source: VersionSource::Auto,
            installed_at: yezi_model::now_secs(),
            install_method: install_plan.target_method,
            install_scope: Some(final_scope),
            install_path: exec_res.install_path,
            asset_name: asset.name.clone(),
            asset_sha256: actual_sha256,
            uninstall_command,
            icon: Some(detail.core.icon.clone()),
            icon_bg: Some(detail.core.icon_bg.clone()),
        };

        // A zero exit code (or a leftover extraction directory) is not an
        // installation receipt. Use the same evidence as My Apps before writing.
        let installed_app =
            super::run_blocking(
                move || match managed::installed_path_present(&installed_app) {
                    Ok(true) => Ok(installed_app),
                    Ok(false) => Err(
                        "未找到已安装的应用程序，无法确认安装成功。请检查安装结果后重试。"
                            .to_string(),
                    ),
                    Err(err) => Err(format!("暂时无法确认安装结果：{err}")),
                },
            )
            .await??;
        {
            let db = state.db()?;
            managed::record_installed(&db, &installed_app).map_err(|e| e.to_string())?;
        }

        Ok(installed_app)
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_plan(
        state: &dyn InstallerHost,
        env: EngineEnv,
        detail: &yezi_model::models::AppDetail,
        asset: &yezi_model::models::ReleaseAsset,
        dest_path: &Path,
        install_plan: &InstallPlan,
        existing: Option<&InstalledApp>,
        before_static_ver: Option<&str>,
        custom_install_dir: Option<&str>,
    ) -> AppResult<StrategyExecutionResult> {
        let app_id = detail.core.id.clone();
        let app_name = detail.core.name.clone();
        let repo = detail.core.repo.clone();

        match &install_plan.strategy {
            InstallStrategy::NodePmUpgrade => {
                Err("内部规划状态异常：Node 全局包升级应在下载前分流".into())
            }
            InstallStrategy::InPlaceSingleBinary { target_file } => {
                let src = dest_path.to_path_buf();
                let dst = target_file.clone();
                let final_path = super::run_blocking(move || inplace::atomic_swap_file(&src, &dst))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(StrategyExecutionResult {
                    install_path: final_path.to_string_lossy().into_owned(),
                    override_version: None,
                    override_scope: None,
                })
            }
            InstallStrategy::InPlaceSingleBinaryFromArchive {
                target_file,
                archive_kind,
            } => {
                let archive = dest_path.to_path_buf();
                let kind = archive_kind.clone();
                let dst = target_file.clone();
                let hint_repo = repo.clone();
                let hint_name = app_name.clone();
                let final_path = super::run_blocking(move || {
                    inplace::extract_single_binary_for_inplace(
                        &archive,
                        &kind,
                        &dst,
                        &[&hint_repo, &hint_name],
                    )
                })
                .await
                .map_err(|e| e.to_string())??;
                Ok(StrategyExecutionResult {
                    install_path: final_path.to_string_lossy().into_owned(),
                    override_version: None,
                    override_scope: None,
                })
            }
            InstallStrategy::OverlayExternalDedicatedDir {
                target_dir,
                existing_entry,
                archive_kind,
            } => {
                let archive = dest_path.to_path_buf();
                let kind = archive_kind.clone();
                let dir = target_dir.clone();
                let entry = existing_entry.clone();
                let repo_clone = repo.clone();
                let name_clone = app_name.clone();
                let entry_stem = entry
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                let final_path = super::run_blocking(move || -> Result<String, String> {
                    inplace::overlay_external_dedicated_dir_for_app(
                        &archive,
                        &kind,
                        &dir,
                        &[&repo_clone, &name_clone, &entry_stem],
                    )?;
                    if entry.is_file() {
                        Ok(entry.to_string_lossy().into_owned())
                    } else {
                        Ok(resolve_dir_entry_path(&dir, &repo_clone))
                    }
                })
                .await
                .map_err(|e| e.to_string())??;
                Ok(StrategyExecutionResult {
                    install_path: final_path,
                    override_version: None,
                    override_scope: None,
                })
            }
            InstallStrategy::YeziPortableDir {
                app_dir,
                asset_kind,
                create_shortcut,
                is_upgrade,
            } => {
                #[cfg(target_os = "macos")]
                if !*is_upgrade
                    && matches!(
                        asset_kind,
                        AssetKind::PortableZip | AssetKind::PortableTarball
                    )
                {
                    let mac_parent = custom_install_dir
                        .map(paths::expand_env_path)
                        .unwrap_or_else(platform::macos::default_fresh_macos_apps_dir);
                    if let Some(bundle_res) = platform::macos::try_install_app_archive_into(
                        dest_path,
                        asset_kind,
                        &mac_parent,
                        None,
                    )
                    .await?
                    {
                        return Ok(StrategyExecutionResult {
                            install_path: bundle_res.bundle_path.to_string_lossy().into_owned(),
                            override_version: bundle_res.detected_version,
                            override_scope: Some(InstallScope::MacosApp),
                        });
                    }
                }
                #[cfg(not(target_os = "macos"))]
                let _ = custom_install_dir;

                let src = dest_path.to_path_buf();
                let dir = app_dir.clone();
                let kind = asset_kind.clone();
                let id = app_id.clone();
                let name = app_name.clone();
                let repo_clone = repo.clone();
                let policy = if *create_shortcut {
                    ShortcutPolicy::CreateIfMissing
                } else if *is_upgrade && kind != AssetKind::PortableBinary {
                    ShortcutPolicy::RefreshExistingOnly
                } else {
                    ShortcutPolicy::Never
                };
                let binary_file_name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| asset.name.clone());

                let final_path = super::run_blocking(move || -> Result<String, String> {
                    let label = portable::portable_shortcut_label(Some(&name), &id);
                    match kind {
                        AssetKind::PortableZip => {
                            portable::install_portable_zip_into_with_policy(
                                &src,
                                label,
                                &id,
                                &dir,
                                DEFAULT_EXTRACT_LIMITS,
                                policy,
                            )?
                            .into_result()?;
                            Ok(resolve_dir_entry_path(&dir, &repo_clone))
                        }
                        AssetKind::PortableTarball => {
                            portable::install_portable_tarball_into_with_policy(
                                &src,
                                label,
                                &id,
                                &dir,
                                DEFAULT_EXTRACT_LIMITS,
                                policy,
                            )?
                            .into_result()?;
                            Ok(resolve_dir_entry_path(&dir, &repo_clone))
                        }
                        AssetKind::PortableBinary => {
                            portable::install_portable_binary_into_with_policy(
                                &src, label, &id, &dir, policy,
                            )?
                            .into_result()?;
                            let bin_name = clean_portable_binary_name(&binary_file_name);
                            let target = dir.join(bin_name);
                            if target.is_file() {
                                Ok(target.to_string_lossy().into_owned())
                            } else {
                                Ok(resolve_dir_entry_path(&dir, &repo_clone))
                            }
                        }
                        other => Err(format!("便携目录策略不支持资产类型: {}", other.as_str())),
                    }
                })
                .await
                .map_err(|e| e.to_string())??;

                Ok(StrategyExecutionResult {
                    install_path: final_path,
                    override_version: None,
                    override_scope: None,
                })
            }
            InstallStrategy::MacAppBundleSwap {
                target_parent_dir,
                existing_bundle,
                source_kind,
            } => {
                #[cfg(target_os = "macos")]
                {
                    let res = if *source_kind == AssetKind::Dmg {
                        platform::macos::install_dmg_into(
                            dest_path,
                            Some(target_parent_dir),
                            existing_bundle.as_deref(),
                        )
                        .await?
                    } else {
                        platform::macos::install_app_archive_into(
                            dest_path,
                            source_kind,
                            target_parent_dir,
                            existing_bundle.as_deref(),
                        )
                        .await?
                    };
                    Ok(StrategyExecutionResult {
                        install_path: res.bundle_path.to_string_lossy().into_owned(),
                        override_version: res.detected_version,
                        override_scope: None,
                    })
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = (target_parent_dir, existing_bundle, source_kind);
                    platform::InstallOutcome::Skipped(format!(
                        "非 macOS 平台跳过 .app 安装: {:?}",
                        dest_path
                    ))
                    .into_result()?;
                    unreachable!()
                }
            }
            InstallStrategy::LinuxAppImagePlace {
                target_file,
                is_upgrade,
            } => {
                #[cfg(target_os = "linux")]
                {
                    let src = dest_path.to_path_buf();
                    let dst = target_file.clone();
                    let upgrade = *is_upgrade;
                    super::run_blocking(move || {
                        platform::linux::install_appimage_into(&src, &dst, upgrade)?.into_result()
                    })
                    .await
                    .map_err(|e| e.to_string())??;
                    Ok(StrategyExecutionResult {
                        install_path: target_file.to_string_lossy().into_owned(),
                        override_version: None,
                        override_scope: None,
                    })
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = (target_file, is_upgrade);
                    platform::InstallOutcome::Skipped(format!(
                        "非 Linux 平台跳过 AppImage 放置: {:?}",
                        dest_path
                    ))
                    .into_result()?;
                    unreachable!()
                }
            }
            InstallStrategy::ExternalInstaller {
                kind,
                existing_install_path,
                verify_static_version,
            } => {
                (env.run_external_installer)(dest_path, kind, &app_id).await?;

                let mut probed = {
                    let (id, name, repo_c) = (app_id.clone(), app_name.clone(), repo.clone());
                    super::run_blocking(move || {
                        yezi_scanner::AppScanner::resolve_installed_app_path(
                            &name,
                            &id,
                            Some(&repo_c),
                        )
                    })
                    .await
                    .map_err(|e| e.to_string())?
                };
                if probed.is_none() {
                    for _ in 0..5 {
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                        let (id, name, repo_c) = (app_id.clone(), app_name.clone(), repo.clone());
                        if let Some(p) = super::run_blocking(move || {
                            yezi_scanner::AppScanner::resolve_installed_app_path(
                                &name,
                                &id,
                                Some(&repo_c),
                            )
                        })
                        .await
                        .map_err(|e| e.to_string())?
                        {
                            probed = Some(p);
                            break;
                        }
                    }
                }

                #[cfg(target_os = "linux")]
                if probed.is_none() && matches!(kind, AssetKind::Deb | AssetKind::Rpm) {
                    let catalog_ids = state
                        .get_catalog_item(&app_id)
                        .map(|cat| cat.get_native_identifiers())
                        .unwrap_or_default();
                    let (pkg_names, bin_names) = yezi_scanner::AppScanner::linux_candidate_names(
                        &catalog_ids,
                        &[repo.clone(), app_id.clone(), app_name.clone()],
                    );
                    let kind_clone = kind.clone();
                    probed = super::run_blocking(move || {
                        let sys = match kind_clone {
                            AssetKind::Rpm => {
                                platform::linux::resolve_rpm_installed_path(&pkg_names, &bin_names)
                            }
                            _ => {
                                platform::linux::resolve_deb_installed_path(&pkg_names, &bin_names)
                            }
                        };
                        sys.or_else(|| {
                            paths::linux_binary_candidates(&bin_names)
                                .into_iter()
                                .next()
                        })
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                }

                let resolved_path =
                    platform::resolve_post_installer_path(probed, existing_install_path.as_deref());

                if *verify_static_version {
                    let after_static = if !resolved_path.is_empty() {
                        let p = resolved_path.clone();
                        let pkg_names = linux_package_candidates(state, &app_id, &repo, &app_name);
                        let kind_c = kind.clone();
                        super::run_blocking(move || {
                            read_static_version_for_app(&p, Some(&kind_c), &pkg_names)
                        })
                        .await
                        .ok()
                        .flatten()
                    } else {
                        None
                    };
                    platform::verify_external_installer_upgrade(
                        before_static_ver,
                        after_static.as_deref(),
                        &detail.core.latest_version,
                    )?;
                }

                let final_path = if !resolved_path.is_empty() {
                    resolved_path
                } else {
                    existing.map(|e| e.install_path.clone()).unwrap_or_default()
                };

                Ok(StrategyExecutionResult {
                    install_path: final_path,
                    override_version: None,
                    override_scope: None,
                })
            }
        }
    }
}

/// 已下载并通过完整性校验的资产及其来源详情。
struct DownloadedAsset<'a> {
    detail: &'a yezi_model::models::AppDetail,
    asset: &'a yezi_model::models::ReleaseAsset,
    dest_path: &'a Path,
    actual_sha256: String,
}

/// 规划阶段所需的既有安装上下文。
struct PlanContext<'a> {
    effective_mode: InstallMode,
    existing: Option<&'a InstalledApp>,
    existing_layout: &'a InstalledLayout,
    portable_dir: Option<&'a str>,
}

struct StrategyExecutionResult {
    install_path: String,
    override_version: Option<String>,
    override_scope: Option<InstallScope>,
}

fn resolve_dir_entry_path(dir: &Path, repo: &str) -> String {
    yezi_scanner::AppScanner::resolve_executable_path(Some(&dir.to_string_lossy()), None, repo)
        .unwrap_or_else(|| dir.to_string_lossy().into_owned())
}

fn linux_package_candidates(
    state: &dyn InstallerHost,
    app_id: &str,
    repo: &str,
    app_name: &str,
) -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        let catalog_ids = state
            .get_catalog_item(app_id)
            .map(|cat| cat.get_native_identifiers())
            .unwrap_or_default();
        let (pkg_names, _) = yezi_scanner::AppScanner::linux_candidate_names(
            &catalog_ids,
            &[repo.to_string(), app_id.to_string(), app_name.to_string()],
        );
        pkg_names
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (state, app_id, repo, app_name);
        Vec::new()
    }
}

fn installing_status_message(plan: &InstallPlan) -> &'static str {
    match &plan.strategy {
        InstallStrategy::InPlaceSingleBinary { .. }
        | InstallStrategy::InPlaceSingleBinaryFromArchive { .. }
        | InstallStrategy::OverlayExternalDedicatedDir { .. } => "正在原地更新...",
        InstallStrategy::MacAppBundleSwap {
            existing_bundle: Some(_),
            ..
        }
        | InstallStrategy::LinuxAppImagePlace {
            is_upgrade: true, ..
        } => "正在原地更新...",
        InstallStrategy::ExternalInstaller { .. } => "正在调起外部安装程序...",
        InstallStrategy::YeziPortableDir {
            is_upgrade: true, ..
        } => "正在更新便携目录...",
        InstallStrategy::YeziPortableDir { .. }
        | InstallStrategy::MacAppBundleSwap { .. }
        | InstallStrategy::LinuxAppImagePlace { .. } => "正在解压至便携目录...",
        InstallStrategy::NodePmUpgrade => "正在处理...",
    }
}

fn read_static_version_for_app(
    install_path: &str,
    kind: Option<&AssetKind>,
    linux_pkg_names: &[String],
) -> Option<String> {
    let clean = install_path.trim().trim_matches('"');
    if !clean.is_empty() {
        if let Some(v) =
            yezi_scanner::AppScanner::read_exe_version(clean).filter(|s| !s.trim().is_empty())
        {
            return Some(v);
        }
        let entries = yezi_scanner::AppScanner::scan_system_apps();
        if let Some(v) = yezi_scanner::AppScanner::detect_installed_version(
            &entries,
            clean,
            yezi_scanner::AppScanner::read_exe_version,
        ) {
            if !v.trim().is_empty() {
                return Some(v);
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        if !clean.is_empty() {
            if let Some((_, Some(ver))) = platform::linux::resolve_package_owner_by_path(clean) {
                if !ver.trim().is_empty() {
                    return Some(ver);
                }
            }
        }
        if !linux_pkg_names.is_empty() {
            let raw = match kind {
                Some(AssetKind::Rpm) => {
                    platform::linux::resolve_rpm_installed_version(linux_pkg_names)
                }
                Some(AssetKind::Deb) => {
                    platform::linux::resolve_deb_installed_version(linux_pkg_names)
                }
                _ => platform::linux::resolve_deb_installed_version(linux_pkg_names)
                    .or_else(|| platform::linux::resolve_rpm_installed_version(linux_pkg_names)),
            };
            if let Some(v) = raw.map(|s| yezi_scanner::linux::clean_distro_package_version(&s)) {
                if !v.trim().is_empty() {
                    return Some(v);
                }
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (kind, linux_pkg_names);

    None
}

fn is_msix_package_path(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("msix") || e.eq_ignore_ascii_case("msixbundle"))
}

async fn run_external_installer(
    installer_path: &Path,
    kind: &AssetKind,
    app_id: &str,
) -> AppResult<()> {
    let outcome = match kind {
        AssetKind::Msi => {
            #[cfg(target_os = "windows")]
            {
                platform::windows::install_msi(installer_path, app_id).await?
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = app_id;
                platform::InstallOutcome::Skipped(format!(
                    "非 Windows 平台跳过 MSI 安装: {:?}",
                    installer_path
                ))
            }
        }
        AssetKind::SetupExe => {
            #[cfg(target_os = "windows")]
            {
                if is_msix_package_path(installer_path) {
                    platform::windows::install_msix(installer_path).await?
                } else {
                    platform::windows::install_setup_exe(installer_path).await?
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = is_msix_package_path(installer_path);
                platform::InstallOutcome::Skipped(format!(
                    "非 Windows 平台跳过 SetupExe 安装: {:?}",
                    installer_path
                ))
            }
        }
        AssetKind::Dmg => {
            #[cfg(target_os = "macos")]
            {
                platform::macos::install_dmg(installer_path).await?
            }
            #[cfg(not(target_os = "macos"))]
            {
                platform::InstallOutcome::Skipped(format!(
                    "非 macOS 平台跳过 DMG 安装: {:?}",
                    installer_path
                ))
            }
        }
        AssetKind::Pkg => {
            #[cfg(target_os = "macos")]
            {
                platform::macos::install_pkg(installer_path).await?
            }
            #[cfg(not(target_os = "macos"))]
            {
                platform::InstallOutcome::Skipped(format!(
                    "非 macOS 平台跳过 PKG 安装: {:?}",
                    installer_path
                ))
            }
        }
        AssetKind::Deb => {
            #[cfg(target_os = "linux")]
            {
                platform::linux::install_deb(installer_path).await?
            }
            #[cfg(not(target_os = "linux"))]
            {
                platform::InstallOutcome::Skipped(format!(
                    "非 Linux 平台跳过 deb 安装: {:?}",
                    installer_path
                ))
            }
        }
        AssetKind::Rpm => {
            #[cfg(target_os = "linux")]
            {
                platform::linux::install_rpm(installer_path).await?
            }
            #[cfg(not(target_os = "linux"))]
            {
                platform::InstallOutcome::Skipped(format!(
                    "非 Linux 平台跳过 rpm 安装: {:?}",
                    installer_path
                ))
            }
        }
        _ => {
            #[cfg(target_os = "windows")]
            {
                platform::windows::install_fallback_default(installer_path).await?
            }
            #[cfg(not(target_os = "windows"))]
            {
                platform::InstallOutcome::Skipped(format!(
                    "当前平台跳过系统默认处理程序拉起: {:?}",
                    installer_path
                ))
            }
        }
    };
    outcome.into_result()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::InstallLockRegistry;

    #[test]
    fn msix_package_paths_are_detected_case_insensitively() {
        assert!(super::is_msix_package_path(std::path::Path::new(
            "App.msix"
        )));
        assert!(super::is_msix_package_path(std::path::Path::new(
            "App.MSIXBUNDLE"
        )));
        assert!(!super::is_msix_package_path(std::path::Path::new(
            "App-Setup.exe"
        )));
    }

    #[test]
    fn install_lock_registry_blocks_same_id_allows_different_and_releases_on_drop() {
        let reg = InstallLockRegistry::new();
        let guard_a = reg.try_acquire("Owner/JbGit").expect("first lock succeeds");
        assert!(
            reg.try_acquire("owner/jbgit").is_err(),
            "canonical same app_id must be blocked while held"
        );
        let guard_b = reg
            .try_acquire("other/tool")
            .expect("different app_id must succeed concurrently");
        drop(guard_a);
        let guard_a2 = reg
            .try_acquire("owner/jbgit")
            .expect("lock must be released on drop");
        drop(guard_b);
        drop(guard_a2);
    }
}
