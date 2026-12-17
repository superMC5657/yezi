use super::approval::{stale_approval, Approvals, Attempt, InstallFailure, Selection};
use super::download;
use super::inplace;
use super::managed;
use super::paths;
use super::pe_sniff;
use super::plan::{self, InstallPlan, InstallStrategy, InstalledLayout, LayoutProbeContext};
use super::platform;
use super::portable::{self, ShortcutPolicy, DEFAULT_EXTRACT_LIMITS};
use super::single_file::{self, Deployment, Destination};
use super::uninstall;
use super::InstallerHost;
use super::{AssetKind, InstallMode, InstallScope};
use crate::{AppError, AppResult};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use yezi_assets::{DetectedOs, TargetHost};
use yezi_model::models::{DownloadProgressPayload, DownloadState, InstalledApp, VersionSource};
use yezi_net::events::DownloadProgressEventExt;
use yezi_net::events::EventHub;

/// 基于规范小写 `app_id` 的并发互斥锁注册表，防止同一应用安装/更新/卸载并发踩踏。
#[derive(Default)]
pub struct InstallLockRegistry {
    approvals: Approvals,
    pub(super) leftovers: super::leftovers::Sessions,
    pub(super) coordinator: super::coordination::Coordinator,
}
pub use super::coordination::InstallLockGuard;

/// 统一安装/更新请求（`InstallerFacade::install_app` 的唯一入参）。
///
/// `asset_name` 为空时由规划器自动选包；`custom_install_dir` 仅作用于新装便携目录；
/// `allow_unverified` 为 `true` 时必须通过 `install_app_with_approval` 提交本次确认。
#[derive(Debug, Clone, Default)]
pub struct InstallRequest {
    pub app_id: String,
    pub asset_name: Option<String>,
    pub custom_install_dir: Option<String>,
    /// With custom_install_dir, request a single executable directly under that directory.
    pub single_file_name: Option<String>,
    /// One-shot confirmation for binding the current external file and updating it.
    pub binding_token: Option<String>,
    pub allow_unverified: bool,
    pub mode: InstallMode,
}

impl InstallRequest {
    fn preview_single_file(&self, os: DetectedOs) -> Result<Option<PathBuf>, String> {
        let Some(name) = &self.single_file_name else {
            return Ok(None);
        };
        let dir = self.custom_install_dir.as_deref().ok_or("请选择安装目录")?;
        single_file::preview_for(dir, name, os).map(Some)
    }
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
    /// Platform evidence reader. Not exposed to IPC, app manifests or settings.
    pub read_static_version: fn(&str, Option<&AssetKind>, &[String]) -> Option<String>,
}

impl From<TargetHost> for EngineEnv {
    fn from(host: TargetHost) -> Self {
        Self {
            host,
            read_static_version: read_static_version_for_app,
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
        Err(e @ AppError::InstallNeedsVerification) => {
            (DownloadState::InstallNeedsVerification, e.to_string())
        }
        Err(e @ AppError::RestartRequired(_)) => (DownloadState::RestartRequired, e.to_string()),
        Err(e) if e.is_cancelled() => (DownloadState::Cancelled, "安装已取消".to_string()),
        Err(e) => (
            DownloadState::Error,
            yezi_net::log_support::installer_diagnostic(&e.to_string()),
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
        match Self::uninstall_reviewed(state, app_id, None, false).await? {
            super::leftovers::Outcome::Done { .. } => Ok(true),
            super::leftovers::Outcome::Cancelled => Ok(false),
            super::leftovers::Outcome::NeedsReview { message } => Err(message.into()),
            super::leftovers::Outcome::Confirm { token, .. } => {
                super::leftovers::revoke(state, &token);
                Err("请先预览并确认卸载".into())
            }
        }
    }

    pub async fn uninstall_reviewed(
        state: &dyn InstallerHost,
        app_id: &str,
        token: Option<String>,
        purge: bool,
    ) -> AppResult<super::leftovers::Outcome> {
        let _lock = state.install_locks().try_acquire(app_id)?;
        state.install_locks().approvals.invalidate(app_id);
        let started = std::time::Instant::now();
        let trace = yezi_net::z_log::new_trace_id();
        let mut start_ev = yezi_net::z_log::WideEvent::new("installer", "uninstall start");
        start_ev.field("id", app_id).field("t", &trace);
        start_ev.info();

        let reviews = &state.install_locks().leftovers.reviews;
        if token.is_none() {
            reviews.revoke_app(app_id);
        }
        let previous = token.clone();
        let res = _lock
            .scope(uninstall::uninstall_app_by_scope(
                state, app_id, token, purge,
            ))
            .await;
        if let Some(token) = previous {
            reviews.revoke(&token);
        }
        match &res {
            Ok((super::leftovers::Outcome::Done { .. }, method)) => {
                let mut ev = yezi_net::z_log::WideEvent::new("installer", "uninstall done")
                    .with_started(started);
                ev.field("id", app_id)
                    .field("t", &trace)
                    .dev("method", method);
                ev.info();
            }
            Ok((outcome, _)) => {
                let label = if matches!(outcome, super::leftovers::Outcome::Cancelled) {
                    "uninstall cancelled"
                } else if matches!(outcome, super::leftovers::Outcome::NeedsReview { .. }) {
                    "uninstall needs review"
                } else {
                    "uninstall preview"
                };
                let mut ev =
                    yezi_net::z_log::WideEvent::new("installer", label).with_started(started);
                ev.field("id", app_id).field("t", &trace);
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
        let mut req = req;
        if let Some(token) = req.binding_token.take() {
            if req.mode != InstallMode::Update
                || req.allow_unverified
                || approval.is_some()
                || req.custom_install_dir.is_some()
                || req.single_file_name.is_some()
            {
                return Err(stale_approval().into());
            }
            super::actions::bind_for_update(state, _lock.clone(), &req.app_id, &token)?;
        }
        let mut attempt = locks.approvals.begin(&req, approval.as_deref())?;
        let started = std::time::Instant::now();
        let trace = yezi_net::z_log::new_trace_id();
        let mut start_ev = yezi_net::z_log::WideEvent::new("installer", "install start");
        start_ev.field("id", &req.app_id).field("t", &trace);
        start_ev.info();

        // Keep the large download / installation future off nested shell,
        // event and task-local frames on the default Tokio worker stack.
        let res = _lock
            .scope(Box::pin(Self::install_or_update_inner(
                hub,
                state,
                &req,
                env,
                &mut attempt,
            )))
            .await;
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
        let (existing, instance, custom_portable_dir, custom_scan_dirs, revision) = {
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
            let instance = if existing.is_some() {
                Some(db.installation(&req.app_id)?)
            } else {
                None
            };
            (
                existing,
                instance,
                portable_dir,
                scan_dirs,
                db.installation_revision(&req.app_id)?,
            )
        };

        if req.single_file_name.is_some() && (existing.is_some() || req.mode == InstallMode::Update)
        {
            return Err("升级必须保留现有程序名".into());
        }
        req.preview_single_file(host.os)?;
        let mut effective_mode = plan::resolve_effective_mode(
            req.mode,
            existing.is_some(),
            req.custom_install_dir.is_some(),
            req.asset_name.is_some(),
        );

        let mut existing_layout = if let Some(ref ex) = existing {
            let mut ctx = LayoutProbeContext::from_settings(
                &req.app_id,
                &ex.app_name,
                ex.app_id.rsplit('/').next().unwrap_or(&ex.app_id),
                custom_portable_dir.as_deref(),
                custom_scan_dirs,
            );
            ctx.host = host;
            let ex_cloned = ex.clone();
            let package_probe = state.package_probe();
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
                    ctx.system_import_owner = package_probe(&ex_cloned.install_path);
                }
                plan::inspect_existing_layout(&ex_cloned, &ctx)
            })
            .await?
        } else {
            InstalledLayout::None
        };

        if let Some(guard) = super::coordination::current_guard() {
            if let Some(app) = &existing {
                let identity = state.db()?.installation(&app.app_id)?;
                if identity.layout == "directory" {
                    let files =
                        super::protected::Files::checked(app, identity.file_proof.as_deref())?;
                    guard.lock_path(&files.root)?;
                }
                if identity.layout != "single_file" {
                    if let InstalledLayout::ExternalDedicatedDir { app_dir, .. } = &existing_layout
                    {
                        guard.lock_path(app_dir)?;
                    }
                }
                guard.lock_installed(app)?;
            }
            guard.invalidate()?;
        }
        // Download format and placement are independent. A ZIP-derived binary
        // in a shared directory never becomes an owned directory during update.
        if let Some(app) = &existing {
            // A removal-only grant must never route a single executable through a directory overlay.
            if instance
                .as_ref()
                .is_some_and(|i| i.layout == "unknown" && i.removal_grant.is_some())
                || (matches!(
                    existing_layout,
                    InstalledLayout::ExternalDedicatedDir { .. }
                ) && instance
                    .as_ref()
                    .is_some_and(|i| i.layout == "unknown" && super::tools::external_file(app, i))
                    && super::tools::standalone_candidate(state, app)?)
            {
                return Err("缺少单文件升级凭据，请先核对目标".into());
            }
            if instance.as_ref().is_some_and(|i| i.layout == "single_file") {
                if instance
                    .as_ref()
                    .is_some_and(|i| super::tools::external_file(app, i))
                    && !super::tools::standalone_candidate(state, app)?
                {
                    return Err("单文件安装布局已变化，请重新核对".into());
                }
                super::tools::reject_package_entry(state, app)?;
                if !matches!(
                    existing_layout,
                    InstalledLayout::ExternalSingleBinary { .. }
                        | InstalledLayout::ExternalDedicatedDir { .. }
                        | InstalledLayout::YeziPortableDir { .. }
                ) {
                    return Err("单文件安装归属或路径已变化，请重新核对".into());
                }
                existing_layout = InstalledLayout::ExternalSingleBinary {
                    binary_path: PathBuf::from(&app.install_path),
                    parent_is_shared: true,
                };
            }
            if matches!(
                existing_layout,
                InstalledLayout::ExternalSingleBinary { .. }
                    | InstalledLayout::ExternalPkgManager { .. }
            ) {
                if req.custom_install_dir.is_some() {
                    return Err("不能在升级时改变受管程序位置".into());
                }
                effective_mode = InstallMode::Update;
            }
        }

        if effective_mode == InstallMode::Install {
            if let Some(instance) = &instance {
                let db = state.db()?;
                super::tools::require_path_detached(&db, instance)?;
            }
        }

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
                managed::record_upgrade(&db, &updated).map_err(|e| e.to_string())?;
                return Ok(updated);
            }
        }

        // 选包（含更新资产亲和与 Fail-Closed 格式检查）
        let mut session = download::DownloadSession::begin(hub, state, &req.app_id);
        let (detail, asset) = session
            .prepare(download::select_download_asset_with_plan(
                state,
                &req.app_id,
                effective_mode,
                &existing_layout,
                req.asset_name.as_deref(),
                host,
            ))
            .await?;

        let custom_download_dir = download::resolve_download_dir(state);
        attempt.check(
            &state.install_locks().approvals,
            req,
            Selection {
                revision,
                instance: instance.as_ref(),
                detail_id: &detail.core.id,
                version: &detail.core.latest_version,
                asset: &asset,
                mode: effective_mode,
                layout: &existing_layout,
                portable_dir: custom_portable_dir.as_deref(),
                download_dir: custom_download_dir.as_deref(),
            },
        )?;
        // The ordinary download cache may itself be the shared bin. A colliding
        // cache entry must never overwrite an executable before verification.
        if !single_file::safe_component(&asset.name) {
            return Err("资产名不安全".into());
        }
        let download_stage = crate::installer::protected::private_builder()
            .prefix("yezi-install-")
            .tempdir()?;
        let (dest_path, actual_sha256) = session
            .transfer(&asset, Some(download_stage.path()), true)
            .await
            .map_err(download::into_app_error)?;

        let checksum_verified = asset
            .sha256
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());

        // 下载完成后的每一步（嗅探、规划、执行、落库）失败都必须把注册表快照写成终态 `error`，
        // 否则快照会停留在下载器写下的 `verified` / `completed_unverified`。
        let outcome = Box::pin(Self::install_downloaded(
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
                instance,
                revision,
                effective_mode,
                existing: existing.as_ref(),
                existing_layout: &existing_layout,
                portable_dir: custom_portable_dir.as_deref(),
            },
        ))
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
            instance,
            revision,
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

        let placement = match &install_plan.strategy {
            InstallStrategy::InPlaceSingleBinary { target_file }
            | InstallStrategy::InPlaceSingleBinaryFromArchive { target_file, .. } => {
                let kind = match &install_plan.strategy {
                    InstallStrategy::InPlaceSingleBinaryFromArchive { archive_kind, .. } => {
                        archive_kind.clone()
                    }
                    _ => AssetKind::PortableBinary,
                };
                Some((
                    kind,
                    Destination::Upgrade {
                        target: target_file.clone(),
                        instance: instance.ok_or("缺少安装实例")?,
                    },
                ))
            }
            InstallStrategy::YeziPortableDir {
                app_dir,
                asset_kind,
                is_upgrade: false,
                ..
            } if existing.is_none() => {
                // A different file can appear during the download.
                let selected = req.preview_single_file(host.os)?;
                Some((
                    asset_kind.clone(),
                    Destination::Fresh {
                        app_dir: app_dir.clone(),
                        selected,
                    },
                ))
            }
            _ if req.single_file_name.is_some() => {
                return Err("不是可独立部署的单文件程序，请重新选择安装方式".into())
            }
            _ => None,
        };
        if let Some((kind, destination)) = placement {
            let deployment = Deployment {
                app: InstalledApp {
                    app_id: detail.core.id.clone(),
                    app_name: detail.core.name.clone(),
                    version: detail.core.latest_version.clone(),
                    version_source: VersionSource::Auto,
                    installed_at: yezi_model::now_secs(),
                    install_method: install_plan.target_method.clone(),
                    install_scope: Some(install_plan.target_scope),
                    install_path: String::new(),
                    asset_name: asset.name.clone(),
                    asset_sha256: actual_sha256.clone(),
                    uninstall_command: None,
                    icon: Some(detail.core.icon.clone()),
                    icon_bg: Some(detail.core.icon_bg.clone()),
                },
                source: dest_path.to_owned(),
                kind,
                host,
                guard: super::coordination::current_guard().ok_or("缺少安装锁")?,
                db: state.history_db().ok_or("缺少持久存储")?,
                data_dir: state.installer_data_dir().ok_or("缺少数据目录")?,
                revision,
                destination,
            };
            if let Some(app) = super::run_blocking(move || deployment.deploy()).await?? {
                return Ok(app);
            }
        }

        let before_static_ver = match (existing, &install_plan.strategy) {
            (
                Some(ex),
                InstallStrategy::ExternalInstaller {
                    kind,
                    verify_static_version: true,
                    ..
                },
            ) if *kind != AssetKind::Deb
                && ex.version_source == VersionSource::Auto
                && !ex.version.trim().is_empty() =>
            {
                let path = ex.install_path.clone();
                let pkg_names = linux_package_candidates(
                    state,
                    &detail.core.id,
                    &detail.core.repo,
                    &detail.core.name,
                );
                let kind_c = kind.clone();
                super::run_blocking(move || {
                    (env.read_static_version)(&path, Some(&kind_c), &pkg_names)
                })
                .await
                .ok()
                .flatten()
            }
            _ => None,
        };

        #[cfg(windows)]
        let (before, previous) = if state.windows_discovery() {
            let name = detail.core.name.clone();
            let previous = if let Some(app) = existing {
                let db = state.db()?;
                managed::receipt(&db, app)?
            } else {
                None
            };
            (
                super::run_blocking(move || super::leftovers::capture(&name)).await?,
                previous,
            )
        } else {
            (Vec::new(), None)
        };
        let mut portable_upgrade = None;
        let directory = if let InstallStrategy::YeziPortableDir {
            app_dir,
            is_upgrade,
            ..
        } = &install_plan.strategy
        {
            let guard = super::coordination::current_guard().ok_or("缺少安装锁")?;
            guard.lock_path(app_dir)?;
            super::protected::owned(state, &detail.core.id, app_dir)?;
            if *is_upgrade {
                let app = existing.ok_or("没有原安装")?;
                let instance = state.db()?.installation(&app.app_id)?;
                let files = super::protected::Files::checked(app, instance.file_proof.as_deref())?;
                if files.root != *app_dir {
                    return Err("原安装目录已变化".into());
                }
                portable_upgrade = Some(files);
            } else if app_dir.try_exists().map_err(|e| e.to_string())? {
                return Err(
                    "目标目录已存在，不会替换。重新安装时请选择其他便携父目录，或核对原位置后纳管"
                        .into(),
                );
            }
            guard.invalidate()?;
            Some(app_dir.clone())
        } else {
            None
        };
        let journal = super::review::Previous::new(state, existing)?;
        #[cfg(target_os = "linux")]
        let (deb_result, receipt) = if matches!(
            &install_plan.strategy,
            InstallStrategy::ExternalInstaller {
                kind: AssetKind::Deb,
                ..
            }
        ) {
            let mut hints = state
                .get_catalog_item(&detail.core.id)
                .map(|c| c.get_native_identifiers())
                .unwrap_or_default();
            hints.push(detail.core.name.clone());
            let result = super::deb::deploy(
                state,
                env.run_external_installer,
                dest_path,
                &actual_sha256,
                super::deb::Target {
                    id: &detail.core.id,
                    name: &detail.core.name,
                    asset: &asset.name,
                    release: &detail.core.latest_version,
                    revision,
                },
                hints,
                existing,
            )
            .await?;
            (
                Some(StrategyExecutionResult {
                    install_path: result.path,
                    override_version: Some(result.version),
                    override_scope: None,
                    image_proof: None,
                    backup: None,
                }),
                Some((result.receipt, result.intent)),
            )
        } else {
            (None, None)
        };
        #[cfg(not(target_os = "linux"))]
        let deb_result: Option<StrategyExecutionResult> = None;
        let exec_res = if let Some(result) = deb_result {
            result
        } else {
            Self::execute_plan(
                state,
                env,
                detail,
                dest_path,
                &install_plan,
                ExecutionOptions {
                    revision,
                    sha256: &actual_sha256,
                    before_static_ver: before_static_ver.as_deref(),
                    custom_install_dir: req.custom_install_dir.as_deref(),
                    portable_upgrade,
                    journal: journal.clone(),
                },
            )
            .await?
        };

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
            let resolve = state.uninstaller_source();
            super::run_blocking(move || resolve(&name, &id, &path, prev_cmd.as_deref())).await?
        };

        let preserve_version = matches!(
            install_plan.strategy,
            InstallStrategy::ExternalInstaller { .. }
        ) && exec_res.override_version.is_none();
        let previous_version = existing.filter(|_| preserve_version);
        let installed_app = InstalledApp {
            app_id: detail.core.id.clone(),
            app_name: detail.core.name.clone(),
            version: exec_res
                .override_version
                .or_else(|| previous_version.map(|old| old.version.clone()))
                .unwrap_or_else(|| {
                    if preserve_version {
                        String::new()
                    } else {
                        detail.core.latest_version.clone()
                    }
                }),
            version_source: previous_version.map_or(VersionSource::Auto, |old| old.version_source),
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
        #[cfg(windows)]
        let receipt = if state.windows_discovery() {
            let app = installed_app.clone();
            super::run_blocking(move || {
                super::leftovers::attest(&before, &app, previous.as_deref())
            })
            .await?
        } else {
            "[]".to_owned()
        };
        #[cfg(target_os = "macos")]
        let is_bundle = final_scope == InstallScope::MacosApp
            || matches!(
                install_plan.strategy,
                InstallStrategy::MacAppBundleSwap { .. }
            );
        #[cfg(target_os = "macos")]
        let bundle_proof = if is_bundle {
            let expected = exec_res.image_proof.clone();
            if let Some(seal) = &expected {
                if super::bundle::prove(&installed_app)? != *seal {
                    return Err("发布后应用包身份变化，未授权自动移除".into());
                }
            }
            expected
        } else {
            None
        };
        let appimage_proof = exec_res
            .image_proof
            .as_ref()
            .filter(|_| {
                matches!(
                    install_plan.strategy,
                    InstallStrategy::LinuxAppImagePlace { .. }
                )
            })
            .cloned();
        if let Some(expected) = &appimage_proof {
            if single_file::proof(Path::new(&installed_app.install_path))? != *expected {
                return Err("AppImage 落盘后身份变化，请核对".into());
            }
        }
        #[cfg(windows)]
        let official = if final_scope == InstallScope::SystemInstaller {
            uninstall::official_proof(state, &installed_app)
        } else {
            None
        };
        // A macOS archive can resolve to an application bundle only after
        // unpacking. Its final scope, not the provisional plan, owns proof.
        let portable_proof =
            if let Some(root) = directory.filter(|_| final_scope == InstallScope::YeziPortable) {
                let row = installed_app.clone();
                let staged = exec_res.image_proof.ok_or("缺少暂存文件凭据")?;
                Some(
                    super::run_blocking(move || -> AppResult<String> {
                        super::protected::Files::attest(&root, &row, &staged)?;
                        Ok(staged)
                    })
                    .await??,
                )
            } else {
                None
            };
        {
            let db = state.db()?;
            db.durable(|| {
                if db.installation_revision(&installed_app.app_id)?!=revision { return Err(rusqlite::Error::InvalidQuery); }
                if matches!(install_plan.strategy,InstallStrategy::ExternalInstaller{..}) { super::external_check::complete(&db,&installed_app.app_id, revision)?; }
                if let Some(backup)=&exec_res.backup {journal.finish(&db,backup)?;}
                if existing.is_some() && install_plan.mode==InstallMode::Update {
                    managed::record_upgrade(&db, &installed_app)?;
                } else {
                    managed::record_installed(&db, &installed_app)?;
                }
                if let Some(proof)=&appimage_proof {
                    db.exec_write("UPDATE installation_instances SET layout='appimage',ownership=?3,file_proof=?1 WHERE app_id=?2",rusqlite::params![proof,installed_app.app_id,if final_scope==InstallScope::YeziPortable{"yezi"}else{"external"}])?;
                }
                #[cfg(target_os="macos")]
                if is_bundle {
                    db.exec_write("UPDATE installation_instances SET layout='bundle',ownership=?3,file_proof=?1 WHERE app_id=?2",rusqlite::params![bundle_proof,installed_app.app_id,if final_scope==InstallScope::MacosApp{"yezi"}else{"external"}])?;
                }
                if let Some(proof)=&portable_proof {
                    db.exec_write("UPDATE installation_instances SET layout='directory',ownership='yezi',file_proof=?1 WHERE app_id=?2",rusqlite::params![proof,installed_app.app_id])?;
                }
                #[cfg(windows)]
                if final_scope==InstallScope::SystemInstaller{
                    db.exec_write("UPDATE installation_instances SET layout='official',ownership='system',file_proof=?1 WHERE app_id=?2",rusqlite::params![official,installed_app.app_id])?;
                }
                #[cfg(windows)]
                managed::save_receipt(&db, &installed_app, &receipt)?;
                #[cfg(target_os = "linux")]
                if let Some((receipt,intent)) = receipt {
                    managed::save_receipt(&db, &installed_app, &receipt)?;
                    intent.finish(&db)?;
                }
                Ok(())
            })?;
        }

        #[cfg(windows)]
        if existing.is_none()
            && portable_proof.is_some()
            && matches!(
                install_plan.strategy,
                InstallStrategy::YeziPortableDir {
                    create_shortcut: true,
                    ..
                }
            )
        {
            if let Some(desktop) = state.desktop_dir() {
                let app = installed_app.clone();
                let created = super::run_blocking(move || {
                    paths::create_desktop_shortcut(
                        &desktop,
                        &app.app_name,
                        Path::new(&app.install_path),
                    )
                })
                .await?;
                if let Some((link, proof)) = created {
                    let db = state.db()?;
                    if db.durable(||{
                        if db.installation_revision(&installed_app.app_id)?!=revision+1{return Err(rusqlite::Error::InvalidQuery)}
                        let instance=db.installation(&installed_app.app_id)?;
                        db.exec_write("INSERT INTO desktop_shortcuts(installation_id,path,target,proof) VALUES(?1,?2,?3,?4)",
                            rusqlite::params![instance.installation_id,link.to_string_lossy(),installed_app.install_path,proof])
                    }).is_err(){log::warn!("快捷方式未登记，将保留该链接")}
                }
            }
        }

        Ok(installed_app)
    }

    async fn execute_plan(
        state: &dyn InstallerHost,
        env: EngineEnv,
        detail: &yezi_model::models::AppDetail,
        dest_path: &Path,
        install_plan: &InstallPlan,
        options: ExecutionOptions<'_>,
    ) -> AppResult<StrategyExecutionResult> {
        let ExecutionOptions {
            revision,
            sha256,
            before_static_ver,
            custom_install_dir,
            portable_upgrade,
            journal,
        } = options;
        let app_id = detail.core.id.clone();
        let app_name = detail.core.name.clone();
        let repo = detail.core.repo.clone();

        match &install_plan.strategy {
            InstallStrategy::NodePmUpgrade => {
                Err("内部规划状态异常：Node 全局包升级应在下载前分流".into())
            }
            InstallStrategy::InPlaceSingleBinary { .. }
            | InstallStrategy::InPlaceSingleBinaryFromArchive { .. } => {
                Err("单文件程序必须使用受控替换流程".into())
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
                let guard = super::coordination::current_guard().ok_or("缺少安装锁")?;
                guard.lock_path(&dir)?;
                super::protected::owned(state, &app_id, &dir)?;
                let expected = single_file::proof(&entry)?;
                guard.invalidate()?;
                let backup = super::run_blocking(move || {
                    inplace::overlay_external_dedicated_dir_for_app(
                        &archive,
                        &kind,
                        &dir,
                        &[&repo_clone, &name_clone, &entry_stem],
                        &entry,
                        &expected,
                        env.host,
                        &journal,
                    )
                })
                .await??;
                Ok(StrategyExecutionResult {
                    image_proof: None,
                    backup: Some(backup),
                    install_path: existing_entry.to_string_lossy().into_owned(),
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
                        platform::macos::Placement {
                            app_id: app_id.clone(),
                            journal: journal.clone(),
                            old: None,
                        },
                    )
                    .await?
                    {
                        return Ok(StrategyExecutionResult {
                            image_proof: bundle_res.proof,
                            backup: bundle_res.backup,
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
                let policy = if *create_shortcut {
                    ShortcutPolicy::CreateIfMissing
                } else if *is_upgrade && kind != AssetKind::PortableBinary {
                    ShortcutPolicy::RefreshExistingOnly
                } else {
                    ShortcutPolicy::Never
                };
                let policy = portable::StagingPolicy {
                    host: env.host,
                    validate: portable::validate_staged_program,
                    journal,
                    shortcuts: policy,
                    destination: portable_upgrade.map_or(
                        portable::DirectoryDestination::Fresh,
                        portable::DirectoryDestination::Upgrade,
                    ),
                };
                let entry =
                    super::run_blocking(move || -> Result<portable::PortableEntry, String> {
                        let label = portable::portable_shortcut_label(Some(&name), &id);
                        let entry = match kind {
                            AssetKind::PortableZip | AssetKind::PortableTarball => {
                                portable::install_portable_archive_entry(
                                    &src,
                                    &kind,
                                    label,
                                    &id,
                                    &dir,
                                    DEFAULT_EXTRACT_LIMITS,
                                    policy,
                                )?
                            }
                            AssetKind::PortableBinary => portable::install_portable_binary_entry(
                                &src, label, &id, &dir, policy,
                            )?,
                            other => {
                                return Err(format!(
                                    "便携目录策略不支持资产类型: {}",
                                    other.as_str()
                                ))
                            }
                        };
                        Ok(entry)
                    })
                    .await
                    .map_err(|e| e.to_string())??;

                Ok(StrategyExecutionResult {
                    image_proof: Some(entry.proof),
                    backup: entry.backup,
                    install_path: entry.main.to_string_lossy().into_owned(),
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
                    let old = if let Some(path) = existing_bundle {
                        super::protected::owned(state, &app_id, path)?;
                        let db = state.db()?;
                        let app = db.get_installed_app(&app_id)?.ok_or("缺少原应用包记录")?;
                        let instance = db.installation(&app_id)?;
                        let bound = matches!(
                            (instance.ownership.as_str(), install_plan.target_scope),
                            ("yezi", InstallScope::MacosApp)
                                | ("external", InstallScope::ExternalInplace)
                        );
                        if !bound
                            || instance.layout != "bundle"
                            || Path::new(&app.install_path) != path
                            || install_plan.mode != InstallMode::Update
                        {
                            return Err("无法确认原应用所有权，拒绝自动更新".into());
                        }
                        Some((app, instance.file_proof.ok_or("缺少原应用包证明")?))
                    } else if install_plan.mode == InstallMode::Update {
                        return Err("缺少原应用包位置，拒绝更新".into());
                    } else {
                        None
                    };
                    let placement = platform::macos::Placement {
                        app_id: app_id.clone(),
                        journal,
                        old,
                    };
                    let res = if *source_kind == AssetKind::Dmg {
                        platform::macos::install_dmg_into(
                            dest_path,
                            Some(target_parent_dir),
                            placement,
                        )
                        .await?
                    } else {
                        platform::macos::install_app_archive_into(
                            dest_path,
                            source_kind,
                            target_parent_dir,
                            placement,
                        )
                        .await?
                    };
                    Ok(StrategyExecutionResult {
                        image_proof: res.proof,
                        backup: res.backup,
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
                    let guard = super::coordination::current_guard().ok_or("缺少安装锁")?;
                    guard.lock_path(&dst)?;
                    super::protected::owned(state, &app_id, &dst)?;
                    let expected = if *is_upgrade {
                        let db = state.db()?;
                        let instance = db.installation(&app_id)?;
                        let old = db.get_installed_app(&app_id)?.ok_or("缺少原安装")?;
                        let bound = matches!(
                            (
                                old.install_scope,
                                instance.ownership.as_str(),
                                install_plan.target_scope
                            ),
                            (
                                Some(InstallScope::ExternalInplace),
                                "external",
                                InstallScope::ExternalInplace
                            ) | (
                                Some(InstallScope::YeziPortable),
                                "yezi",
                                InstallScope::YeziPortable
                            )
                        );
                        if !bound
                            || instance.layout != "appimage"
                            || Path::new(&old.install_path) != dst
                        {
                            return Err("无法核实原 AppImage 的归属和位置，请重新核对".into());
                        }
                        drop(db);
                        super::tools::reject_package_entry(state, &old)?;
                        Some(instance.file_proof.ok_or("缺少旧文件凭据")?)
                    } else {
                        None
                    };
                    guard.invalidate()?;
                    let digest = sha256.to_string();
                    let (identity, backup) = super::run_blocking(move || {
                        platform::linux::place_appimage(
                            &src,
                            &dst,
                            expected.as_deref(),
                            &digest,
                            &journal,
                        )
                    })
                    .await??;
                    Ok(StrategyExecutionResult {
                        image_proof: Some(identity),
                        backup,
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
                // Global discovery may resolve a pre-existing PATH binary or another
                // installation. Only a new or changed entry can prove a fresh install.
                let probe = |packages, with_digest| {
                    external_candidates(
                        state,
                        &app_id,
                        &app_name,
                        &repo,
                        kind,
                        packages,
                        with_digest,
                    )
                };
                let before = if existing_install_path.is_none() {
                    probe(true, true).await?
                } else {
                    Vec::new()
                };
                // Discovery may not include the bound installation; observe that exact
                // entry on both sides, and never let another same-named copy attest it.
                let bound = existing_install_path.as_deref();
                let old_content = if let Some(path) = bound {
                    bound_program_content(path, &app_name, &app_id).await
                } else {
                    None
                };
                let (mut check, replay) = super::external_check::Receipt::prepare(
                    state,
                    &app_id,
                    &app_name,
                    &detail.core.latest_version,
                    bound,
                    old_content,
                    sha256,
                    revision,
                )?;
                // A pending (possibly interrupted) run is observed again, never relaunched.
                // Without an original path or a product-specific receipt, do not guess a fresh target.
                if replay && bound.is_none() {
                    return Err(check.pending_error());
                }
                if !replay {
                    #[cfg(windows)]
                    let _wizard_pins =
                        if matches!(kind, AssetKind::SetupExe | AssetKind::Msi) {
                            let source = dest_path.to_path_buf();
                            let digest = sha256.to_owned();
                            match super::run_blocking(move || {
                                super::leftovers::pin_downloaded(&source, &digest)
                            })
                            .await?
                            {
                                Ok(hold) => Some(hold),
                                Err(err) => {
                                    let err = crate::AppError::from(err);
                                    check.returned(state, &err)?;
                                    return Err(err);
                                }
                            }
                        } else {
                            None
                        };
                    #[cfg(target_os = "linux")]
                    let sealed_rpm = if *kind == AssetKind::Rpm {
                        let source = dest_path.to_path_buf();
                        let digest = sha256.to_owned();
                        match super::run_blocking(move || {
                            super::deb::sealed_package(&source, &digest)
                        })
                        .await?
                        {
                            Ok(sealed) => Some(sealed),
                            Err(err) => {
                                check.returned(state, &err)?;
                                return Err(err);
                            }
                        }
                    } else {
                        None
                    };
                    #[cfg(target_os = "linux")]
                    let dest_path = sealed_rpm.as_ref().map_or(dest_path, |(_, p)| p.as_path());
                    if let Err(error) = (env.run_external_installer)(dest_path, kind, &app_id).await
                    {
                        check.returned(state, &error)?;
                        return Err(error);
                    }
                }
                let old_content = &check.observed;
                let mut probed = None;
                if let Some(path) = bound {
                    let Some((original_entry, expected)) = old_content else {
                        return Err(check.pending_error());
                    };
                    // Confirmation is conservative. Only a replacement of the
                    // bound program, not an unrelated registry/PATH hit or mtime,
                    // proves that the update changed it.
                    // Hash immediately and at most once more for deferred writes,
                    // rather than re-reading large binaries on every polling tick.
                    for delay in [0, 2500] {
                        if delay != 0 {
                            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                        }
                        if let Some((entry, digest)) =
                            bound_program_content(path, &app_name, &app_id).await
                        {
                            if original_entry == &entry && expected != &digest {
                                probed = Some(path.to_string_lossy().into_owned());
                                break;
                            }
                        }
                    }
                    if probed.is_none() {
                        return Err(check.pending_error());
                    }
                } else {
                    for poll in 0..=5 {
                        if poll > 0 {
                            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                        }
                        let candidates = probe(poll == 5, poll == 5).await?;
                        let mut changed =
                            candidates.into_iter().filter(|c| c.changed_since(&before));
                        if let Some(candidate) = changed.next() {
                            // Various native sources may report the same program. Two
                            // distinct new programs are ambiguous, not a first-row win.
                            let entry = candidate.stamp.as_ref().ok().and_then(Option::as_ref);
                            if changed.any(|other| {
                                other
                                    .stamp
                                    .as_ref()
                                    .ok()
                                    .and_then(Option::as_ref)
                                    .map(|v| &v.canonical)
                                    != entry.map(|v| &v.canonical)
                            }) {
                                return Err(check.pending_error());
                            }
                            probed = Some(candidate.path);
                            break;
                        }
                    }
                }
                let resolved_path = platform::resolve_post_installer_path(probed, None);
                if resolved_path.is_empty() {
                    return Err(check.pending_error());
                }
                let mut observed_version = None;
                if *verify_static_version {
                    let after_static = if !resolved_path.is_empty() {
                        let p = resolved_path.clone();
                        let pkg_names = linux_package_candidates(state, &app_id, &repo, &app_name);
                        let kind_c = kind.clone();
                        super::run_blocking(move || {
                            (env.read_static_version)(&p, Some(&kind_c), &pkg_names)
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
                    observed_version = after_static;
                }

                if replay
                    && !observed_version.as_deref().is_some_and(|v| {
                        v.trim_start_matches('v')
                            == detail.core.latest_version.trim_start_matches('v')
                    })
                {
                    return Err(crate::AppError::InstallNeedsVerification);
                }
                Ok(StrategyExecutionResult {
                    image_proof: None,
                    backup: None,
                    install_path: resolved_path,
                    override_version: observed_version,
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
    instance: Option<yezi_db::lifecycle::Installation>,
    revision: i64,
    effective_mode: InstallMode,
    existing: Option<&'a InstalledApp>,
    existing_layout: &'a InstalledLayout,
    portable_dir: Option<&'a str>,
}

struct ExecutionOptions<'a> {
    revision: i64,
    sha256: &'a str,
    before_static_ver: Option<&'a str>,
    custom_install_dir: Option<&'a str>,
    portable_upgrade: Option<super::protected::Files>,
    journal: super::review::Previous,
}

struct StrategyExecutionResult {
    image_proof: Option<String>,
    backup: Option<PathBuf>,
    install_path: String,
    override_version: Option<String>,
    override_scope: Option<InstallScope>,
}

#[derive(PartialEq, Eq)]
struct ProgramStamp {
    canonical: PathBuf,
    len: u64,
    digest: Option<String>,
}

async fn bound_program_content(path: &Path, name: &str, id: &str) -> Option<(PathBuf, String)> {
    let (path, name, id) = (path.to_owned(), name.to_owned(), id.to_owned());
    super::run_blocking(move || {
        if std::fs::symlink_metadata(&path).ok()?.is_symlink() {
            return None;
        }
        let entry = managed::program_entry(&path, &name, &id).ok()??;
        let meta = std::fs::symlink_metadata(&entry).ok()?;
        if !meta.is_file() || meta.len() == 0 {
            return None;
        }
        let canonical = entry.canonicalize().ok()?;
        let (size, digest) =
            super::downloader_progress::sha256_of_file_blocking(&canonical).ok()?;
        let after = std::fs::symlink_metadata(&entry).ok()?;
        (after.is_file()
            && size == meta.len()
            && size == after.len()
            && meta.modified().ok()? == after.modified().ok()?
            && entry.canonicalize().ok()? == canonical)
            .then_some((canonical, digest))
    })
    .await
    .ok()
    .flatten()
}

struct ExternalCandidate {
    path: String,
    stamp: std::io::Result<Option<ProgramStamp>>,
}

impl ExternalCandidate {
    fn capture(path: String, name: &str, id: &str, with_digest: bool) -> Self {
        // Compare the actual program, never a directory timestamp. An unknown
        // baseline cannot prove a changed program at that same location.
        let stamp = managed::program_entry(Path::new(&path), name, id).and_then(|entry| {
            let Some(entry) = entry else {
                return Ok(None);
            };
            let canonical = entry.canonicalize()?;
            let metadata = std::fs::symlink_metadata(&entry)?;
            if !metadata.is_file() {
                return Ok(None);
            }
            let digest = if with_digest {
                let (len, digest) =
                    super::downloader_progress::sha256_of_file_blocking(&canonical)?;
                if len != metadata.len() || entry.canonicalize()? != canonical {
                    return Ok(None);
                }
                Some(digest)
            } else {
                None
            };
            Ok(Some(ProgramStamp {
                canonical,
                len: metadata.len(),
                digest,
            }))
        });
        Self { path, stamp }
    }

    fn changed_since(&self, before: &[Self]) -> bool {
        let Ok(Some(stamp)) = &self.stamp else {
            return false;
        };
        stamp.len > 0
            && before.iter().all(|old| match &old.stamp {
                Ok(Some(previous)) if previous.canonical == stamp.canonical => previous
                    .digest
                    .as_ref()
                    .zip(stamp.digest.as_ref())
                    .is_some_and(|(a, b)| a != b),
                Ok(Some(_)) => true,
                Ok(None) => true,
                Err(_) => old.path != self.path,
            })
    }
}

async fn external_candidates(
    state: &dyn InstallerHost,
    id: &str,
    name: &str,
    repo: &str,
    kind: &AssetKind,
    packages: bool,
    with_digest: bool,
) -> AppResult<Vec<ExternalCandidate>> {
    let (id, name, repo) = (id.to_owned(), name.to_owned(), repo.to_owned());
    #[cfg(target_os = "linux")]
    let package_probe = (packages && matches!(kind, AssetKind::Deb | AssetKind::Rpm)).then(|| {
        let identifiers = state
            .get_catalog_item(&id)
            .map(|cat| cat.get_native_identifiers())
            .unwrap_or_default();
        (kind.clone(), identifiers)
    });
    #[cfg(not(target_os = "linux"))]
    let _ = (state, kind, packages);
    super::run_blocking(move || {
        let discovered =
            yezi_scanner::AppScanner::resolve_installed_app_path(&name, &id, Some(&repo));
        let candidates = discovered.into_iter();
        #[cfg(target_os = "linux")]
        let candidates =
            candidates.chain(package_probe.into_iter().flat_map(|(kind, identifiers)| {
                let (pkg_names, bin_names) = yezi_scanner::AppScanner::linux_candidate_names(
                    &identifiers,
                    &[repo.clone(), id.clone(), name.clone()],
                );
                let system = match kind {
                    AssetKind::Rpm => {
                        platform::linux::resolve_rpm_installed_path(&pkg_names, &bin_names)
                    }
                    _ => platform::linux::resolve_deb_installed_path(&pkg_names, &bin_names),
                };
                system
                    .into_iter()
                    .chain(paths::linux_binary_candidates(&bin_names))
            }));
        candidates
            .map(|path| ExternalCandidate::capture(path, &name, &id, with_digest))
            .collect()
    })
    .await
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
        InstallStrategy::ExternalInstaller {
            kind: AssetKind::Deb,
            ..
        } => "正在等待系统授权或软件包安装完成…",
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
    fn single_file_request_rechecks_the_destination_each_time() {
        use super::{DetectedOs, InstallRequest};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        #[cfg(unix)]
        let root = root.canonicalize().unwrap();
        let mut req = InstallRequest::default();
        assert_eq!(req.preview_single_file(DetectedOs::Windows).unwrap(), None);
        req.single_file_name = Some("tool.exe".into());
        assert!(req.preview_single_file(DetectedOs::Windows).is_err());
        req.custom_install_dir = Some(root.to_str().unwrap().into());
        let target = root.join("tool.exe");
        assert_eq!(
            req.preview_single_file(DetectedOs::Windows).unwrap(),
            Some(target.clone())
        );
        std::fs::write(&target, b"user file").unwrap();
        assert!(req.preview_single_file(DetectedOs::Windows).is_err());
        assert_eq!(std::fs::read(target).unwrap(), b"user file");
    }

    #[test]
    fn installer_evidence_uses_the_program_not_its_parent_directory() {
        use super::ExternalCandidate;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tool.exe");
        let capture = || {
            ExternalCandidate::capture(
                dir.path().to_string_lossy().into_owned(),
                "Tool",
                "owner/tool",
                true,
            )
        };
        let empty_dir = [capture()];
        assert!(!empty_dir[0].changed_since(&[]));
        std::fs::write(&file, b"v1").unwrap();
        let before = [capture()];
        assert!(before[0].changed_since(&empty_dir));
        std::fs::write(dir.path().join("notes.txt"), b"unrelated change").unwrap();
        assert!(!capture().changed_since(&before));
        let same_file = ExternalCandidate::capture(
            file.to_string_lossy().into_owned(),
            "Tool",
            "owner/tool",
            true,
        );
        assert!(!same_file.changed_since(&before));
        std::fs::write(&file, b"v1").unwrap();
        assert!(
            !capture().changed_since(&before),
            "re-writing unchanged bytes is not installation evidence"
        );
        std::fs::write(&file, b"v2").unwrap();
        assert!(capture().changed_since(&before));
    }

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
