use super::approval::{stale_approval, Approvals, Attempt, InstallFailure, Selection};
use super::blocking_io::{self, FileContext, StagedDirectory};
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
use super::{AssetKind, InstallMode, InstallPlacement, InstallScope};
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
/// `asset_name` 为空时由规划器自动选包；`custom_install_dir` 只作用于新装，为空时用设置里的
/// 便携版目录或共享目录；
/// `allow_unverified` 为 `true` 时必须通过 `install_app_with_approval` 提交本次确认。
#[derive(Debug, Clone, Default)]
pub struct InstallRequest {
    pub app_id: String,
    /// “全部更新”清单中用户确认的发布版本。
    pub expected_version: Option<String>,
    pub release_target: Option<yezi_model::models::SharedReleaseTarget>,
    /// 只有未展示详情的快捷入口可以首次解析默认安装包。
    pub quick_install: bool,
    /// Final directory shown in the confirmed location dialog, including any numbered suffix.
    pub expected_install_dir: Option<String>,
    pub asset_name: Option<String>,
    pub custom_install_dir: Option<String>,
    /// 新装放进单独的文件夹，还是共享目录；更新沿用现有位置。
    pub placement: InstallPlacement,
    /// One-shot confirmation for binding the current external file and updating it.
    pub binding_token: Option<String>,
    pub allow_unverified: bool,
    pub mode: InstallMode,
}

impl InstallRequest {
    fn check_destination(&self, actual: Option<&Path>) -> AppResult<()> {
        if let Some(expected) = self.expected_install_dir.as_deref() {
            if actual != Some(Path::new(expected)) {
                return Err("安装位置已变化，请重新选择安装位置".into());
            }
        }
        Ok(())
    }

    fn is_shared(&self) -> bool {
        self.placement == InstallPlacement::Shared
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

#[doc(hidden)]
pub use super::external_identity::{ExpectedProduct, ProductIdentity, ProgramEvidence};

/// Only the embedding application or a test can choose observation sources.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct ExternalEvidenceReader {
    pub installer: fn(&Path, &AssetKind) -> Option<ExpectedProduct>,
    pub candidates: fn(&ExpectedProduct) -> Option<Vec<PathBuf>>,
    pub program: fn(&Path) -> Option<ProgramEvidence>,
    /// Loose registry/scanner lookup by app name, used only after an installer
    /// reported success and no exact product evidence was found.
    pub located: fn(&str, &str) -> Option<Vec<PathBuf>>,
    /// File version of an entry without requiring product metadata.
    pub version: fn(&Path) -> Option<String>,
    #[cfg(target_os = "linux")]
    pub rpm_inventory: fn(&ExpectedProduct) -> Option<super::platform::linux::RpmInventory>,
}

impl Default for ExternalEvidenceReader {
    fn default() -> Self {
        Self {
            installer: super::external_identity::installer_product,
            candidates: super::external_identity::installed_candidates,
            program: super::external_identity::program,
            located: super::external_identity::located_candidates,
            version: super::external_identity::file_version,
            #[cfg(target_os = "linux")]
            rpm_inventory: super::platform::linux::rpm_inventory,
        }
    }
}

/// 引擎运行环境：目标宿主平台与外部安装器执行入口。
#[derive(Clone, Copy)]
pub struct EngineEnv {
    pub host: TargetHost,
    pub run_external_installer: ExternalInstallerRunner,
    /// Platform evidence reader. Not exposed to IPC, app manifests or settings.
    pub external_evidence: ExternalEvidenceReader,
}

impl From<TargetHost> for EngineEnv {
    fn from(host: TargetHost) -> Self {
        Self {
            host,
            external_evidence: ExternalEvidenceReader::default(),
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
        Self::install_or_update_with_env(Some(hub), state, req, super::local_target_host()).await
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
        let _lock = blocking_io::acquire(state, app_id).await?;
        super::publication::reconcile_app_async(state, &_lock, app_id).await?;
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
            super::local_target_host().into(),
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
        let _lock = blocking_io::acquire(state, &req.app_id).await?;
        super::publication::reconcile_app_async(state, &_lock, &req.app_id).await?;
        let mut req = req;
        if req.expected_install_dir.is_some()
            && (req.mode == InstallMode::Update || req.binding_token.is_some())
        {
            return Err(stale_approval().into());
        }
        if let Some(token) = req.binding_token.clone().filter(|t| {
            !t.starts_with(super::appx_receipt::CHOICE_PREFIX)
                && !t.starts_with("deb-repair-details:")
        }) {
            req.binding_token = None;
            if req.mode != InstallMode::Update
                || req.allow_unverified
                || approval.is_some()
                || req.custom_install_dir.is_some()
                || req.is_shared()
            {
                return Err(stale_approval().into());
            }
            super::actions::bind_for_update(state, _lock.clone(), &req.app_id, &token).await?;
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
        let res = match res {
            Err(error) => {
                match super::publication::reconcile_app_async(state, &_lock, &req.app_id).await {
                    Ok(()) => Err(error),
                    Err(recovery) => Err(format!("{error}；安装切换尚未恢复：{recovery}").into()),
                }
            }
            success => success,
        };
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
            Err(AppError::AlreadyCurrent) => {
                let mut ev = yezi_net::z_log::WideEvent::new("installer", "install skipped")
                    .with_started(started);
                ev.field("id", &req.app_id).field("t", &trace);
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
        let (
            existing,
            instance,
            custom_portable_dir,
            configured_shared_dir,
            scan_raw,
            revision,
            bound_rpm,
            stale,
        ) = {
            let db = state.db()?;
            let existing = db
                .get_installed_app(&req.app_id)
                .map_err(|e| e.to_string())?;
            let managed = db.get_managed_record(&req.app_id)?;
            // 自行更新时链接可能短暂消失。盘点只隐藏这一行，取消管理后才能改由 YeZi 安装。
            if managed.as_ref().is_some_and(InstalledApp::is_self_managed) {
                if existing.is_none() {
                    return Err("此程序由它自己更新，链接暂不可用。可等待链接恢复，或在「导入应用」中取消管理后再安装".into());
                }
                return Err(super::SELF_MANAGED_INSTALL.into());
            }
            // 普通程序被外部删除后，允许用新装修复缺失的安装。
            let stale = existing.is_none() && managed.is_some();
            if req.expected_install_dir.is_some() && existing.is_some() {
                return Err("应用已安装，请刷新后重试".into());
            }
            let bound_rpm = managed.is_some_and(|a| a.install_method == "rpm");
            // 旧更新入口不能把已卸载/已隐藏的受管软件降为新装，绕过原包管理器。
            if req.mode == InstallMode::Update && existing.is_none() {
                return Err("应用已不在已安装列表，请刷新后重试".into());
            }
            if existing
                .as_ref()
                .is_some_and(|a| a.install_method == super::appx_receipt::IMPORTED)
                && req.asset_name.is_none()
            {
                return Err("此应用包已由 Windows 在 YeZi 之外更新。请在详情中选择要安装的应用包，再确认系统部署".into());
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
            let instance = if existing.is_some() {
                Some(db.installation(&req.app_id)?)
            } else {
                None
            };
            let shared_dir =
                db.shared_dir_for_install(existing.as_ref().map(|app| app.app_id.as_str()))?;
            (
                existing,
                instance,
                portable_dir,
                shared_dir,
                scan_raw,
                db.installation_revision(&req.app_id)?,
                bound_rpm,
                stale,
            )
        };
        if bound_rpm
            && !super::capabilities::for_host(state)
                .await?
                .permits_bound_rpm_update()
        {
            return Err(super::capabilities::RPM_SYSTEM_UPDATE.into());
        }

        let shared_dir = if req.is_shared() {
            if existing.is_some() || req.mode == InstallMode::Update {
                return Err("更新会沿用现有位置，不能改放到共享目录".into());
            }
            let dir = super::paths::shared_dir(
                req.custom_install_dir
                    .as_deref()
                    .or(configured_shared_dir.as_deref()),
            );
            req.check_destination(Some(&dir))?;
            let checked = dir.clone();
            super::run_blocking(move || single_file::check_shared_dir(&checked)).await??;
            Some(dir)
        } else {
            None
        };
        let deb_details = req
            .binding_token
            .as_deref()
            .filter(|s| s.starts_with("deb-repair-details:"));
        if deb_details.is_some()
            && (host.os != DetectedOs::Linux
                || req.allow_unverified
                || req.custom_install_dir.is_some()
                || req.is_shared())
        {
            return Err("此操作只用于核对 Linux 软件包依赖；未启动软件中心".into());
        }
        #[cfg(target_os = "linux")]
        if host.os == DetectedOs::Linux {
            super::deb::stop_known_blocked_repair(state, &req.app_id, deb_details).await?;
        }
        if deb_details.is_some() {
            return Err("此依赖详情选择已过期；未启动软件中心。请重新核对安装记录".into());
        }
        let mut effective_mode = plan::resolve_effective_mode(
            req.mode,
            existing.is_some(),
            req.custom_install_dir.is_some(),
            req.asset_name.is_some(),
        );

        let mut existing_layout = if let Some(ref ex) = existing {
            let system_import_owner = None;
            #[cfg(target_os = "linux")]
            let mut system_import_owner = system_import_owner;
            #[cfg(target_os = "linux")]
            if host.os == yezi_assets::DetectedOs::Linux && ex.install_method == "system_import" {
                let receipt = { super::managed::receipt(&*state.db()?, ex)? };
                if receipt.is_none() {
                    super::deb::guard_legacy_import_async(state, ex).await?;
                } else if receipt
                    .as_deref()
                    .is_some_and(|s| super::deb::Identity::parse(s).is_ok())
                {
                    // Route using the selected instance's bound package, not a
                    // new path-only guess. deploy() rechecks the actual owner.
                    system_import_owner = Some(Some(AssetKind::Deb));
                }
            }
            let ex_cloned = ex.clone();
            let app_id = req.app_id.clone();
            let portable = custom_portable_dir.clone();
            let shared = configured_shared_dir.clone();
            let package_probe = state.package_probe();
            super::run_blocking(move || {
                let scan_dirs = yezi_scanner::scan_dirs::parse_stored(Some(&scan_raw))
                    .into_iter()
                    .map(|s| paths::expand_env_path(&s))
                    .collect();
                let mut ctx = LayoutProbeContext::from_settings(
                    &app_id,
                    &ex_cloned.app_name,
                    ex_cloned
                        .app_id
                        .rsplit('/')
                        .next()
                        .unwrap_or(&ex_cloned.app_id),
                    portable.as_deref(),
                    shared.as_deref(),
                    scan_dirs,
                );
                ctx.host = host;
                ctx.system_import_owner = system_import_owner;
                if ctx.system_import_owner.is_none()
                    && ex_cloned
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
            let installed = existing
                .as_ref()
                .map(|app| -> AppResult<_> {
                    let identity = state.db()?.installation(&app.app_id)?;
                    // Reimported directories can have a manifest but no file proof.
                    // Lock the directory before its entry point takes a shared lock on it.
                    let install_dir = match &existing_layout {
                        InstalledLayout::ExternalDedicatedDir { app_dir, .. }
                        | InstalledLayout::YeziPortableDir { app_dir, .. }
                            if identity.layout != "single_file" =>
                        {
                            Some(app_dir.clone())
                        }
                        _ => None,
                    };
                    Ok((app.clone(), identity, install_dir))
                })
                .transpose()?;
            super::run_blocking(move || -> AppResult<()> {
                if let Some((app, identity, install_dir)) = installed {
                    super::protected::check_entry_owner(&app)?;
                    if identity.layout == "directory" {
                        let files =
                            super::protected::Files::listed(&app, identity.file_proof.as_deref())?;
                        guard.lock_path(&files.root)?;
                    }
                    if let Some(path) = install_dir {
                        guard.lock_path(&path)?;
                    }
                    guard.lock_installed(&app)?;
                }
                guard.invalidate()?;
                Ok(())
            })
            .await??;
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
                    && standalone_candidate(state, app).await?)
            {
                return Err("缺少单文件升级凭据，请先核对目标".into());
            }
            if instance.as_ref().is_some_and(|i| i.layout == "single_file") {
                if instance
                    .as_ref()
                    .is_some_and(|i| super::tools::external_file(app, i))
                    && !standalone_candidate(state, app).await?
                {
                    return Err("单文件安装布局已变化，请重新核对".into());
                }
                reject_package_entry(state, app).await?;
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
                let mut updated =
                    super::node_pm::upgrade_managed(ex, req.expected_version.as_deref()).await?;
                updated.install_scope = Some(early_plan.target_scope);
                let db = state.db()?;
                db.in_write_scope(|| {
                    managed::record_upgrade(&db, &updated)?;
                    super::activity::Before::new(existing, revision).record(
                        &db,
                        &updated,
                        req.mode == InstallMode::Update,
                    );
                    Ok(())
                })?;
                return Ok(updated);
            }
        }

        // 选包（含更新资产亲和与 Fail-Closed 格式检查）
        let mut session = download::DownloadSession::begin(hub, state, &req.app_id);
        let (detail, asset) = session
            .prepare(download::select_bound_asset_with_plan(
                state,
                &req.app_id,
                effective_mode,
                &existing_layout,
                req.asset_name.as_deref(),
                host,
                req.release_target.as_deref(),
                req.quick_install,
            ))
            .await?;

        if let Some(expected) = &req.expected_version {
            if expected.trim().is_empty() || expected != &detail.core.latest_version {
                return Err(format!(
                    "更新版本已变化（已确认 {expected}，当前 {}），请重新检查更新",
                    detail.core.latest_version
                )
                .into());
            }
        }
        if req.expected_install_dir.is_some() && !req.is_shared() {
            let id = detail.core.id.clone();
            let location = yezi_model::models::InstallLocationAsset::from(&asset);
            let chosen = req.custom_install_dir.clone();
            let configured = custom_portable_dir.clone();
            let current = super::run_blocking(move || {
                paths::preview_install_dir(
                    &id,
                    InstallPlacement::Portable,
                    chosen.as_deref(),
                    configured.as_deref(),
                    &location,
                )
            })
            .await??;
            req.check_destination(current.as_deref())?;
        }
        let custom_download_dir = download::resolve_download_dir_async(state).await?;
        let shared_dir_text = shared_dir.as_ref().map(|dir| dir.to_string_lossy());
        download::verify_release_target(state, &detail, &asset, req.release_target.as_deref())?;
        attempt.check(
            &state.install_locks().approvals,
            req,
            Selection {
                detail_id: &detail.core.id,
                release: detail.release.as_ref(),
                version: &detail.core.latest_version,
                asset: &asset,
                mode: effective_mode,
                install_base: shared_dir_text
                    .as_deref()
                    .or(custom_portable_dir.as_deref()),
                download_dir: custom_download_dir.as_deref(),
            },
        )?;
        // The ordinary download cache may itself be the shared bin. A colliding
        // cache entry must never overwrite an executable before verification.
        if !single_file::safe_component(&asset.name) {
            return Err("资产名不安全".into());
        }
        let download_stage = StagedDirectory::create().await?;
        download::verify_release_target(state, &detail, &asset, req.release_target.as_deref())?;
        let transferred = download_stage
            .scope(session.transfer(&asset, Some(download_stage.path()), true))
            .await;
        let (dest_path, actual_sha256) = match transferred {
            Ok(bytes) => bytes,
            Err(error) => {
                download_stage.close().await;
                return Err(download::into_app_error(error));
            }
        };

        let checksum_verified = asset
            .sha256
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());

        // 下载完成后的每一步（嗅探、规划、执行、落库）失败都必须把注册表快照写成终态 `error`，
        // 否则快照会停留在下载器写下的 `verified` / `completed_unverified`。
        let outcome = download_stage
            .scope(Box::pin(Self::install_downloaded(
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
                    stale,
                    effective_mode,
                    existing: existing.as_ref(),
                    existing_layout: &existing_layout,
                    portable_dir: custom_portable_dir.as_deref(),
                    shared_dir,
                },
            )))
            .await;
        download_stage.close().await;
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
            stale,
            effective_mode,
            existing,
            existing_layout,
            portable_dir,
            shared_dir,
        } = ctx;

        let mut effective_mode = effective_mode;
        if let Some(old) = existing {
            let is_package =
                |name: &str| super::capabilities::is_windows_app_package(Path::new(name));
            if super::appx_receipt::is_installed(old) != is_package(&asset.name) {
                if req.asset_name.is_some() {
                    // Explicit switch between MSIX and Win32/portable installs as a fresh install.
                    effective_mode = InstallMode::Install;
                } else {
                    return Err("已有应用与更新包使用不同的 Windows 注册方式，未启动安装器".into());
                }
            }
        }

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
                Some(super::run_blocking(platform::macos::default_fresh_macos_apps_dir).await?)
            }
            #[cfg(not(target_os = "macos"))]
            {
                None
            }
        } else {
            None
        };

        let install_plan = {
            let app_id = detail.core.id.clone();
            let layout = existing_layout.clone();
            let asset = asset.clone();
            let custom = req.custom_install_dir.clone();
            let portable_dir = portable_dir.map(str::to_owned);
            let explicit = req.asset_name.is_some();
            super::run_blocking(move || {
                plan::build_install_plan(plan::PlanInput {
                    app_id: &app_id,
                    mode: effective_mode,
                    layout: &layout,
                    asset: &asset,
                    exe_disposition,
                    host,
                    custom_install_dir: custom.as_deref(),
                    portable_dir: portable_dir.as_deref(),
                    default_macos_apps_dir: mac_default_dir.as_deref(),
                    explicit_asset_selected: explicit,
                })
            })
            .await?
            .map_err(|e| e.to_user_message())?
        };

        // Selection can change during a download, including the suffix of a vacant directory.
        // A portable-looking EXE can turn out to be an installer after inspecting
        // its bytes. Only the wizard controls its destination.
        if matches!(
            install_plan.strategy,
            InstallStrategy::ExternalInstaller {
                kind: AssetKind::SetupExe,
                ..
            }
        ) {
            if req.is_shared() {
                return Err("检测到安装程序，不能放进共享目录。请改选便携版安装包".into());
            }
        } else {
            req.check_destination(match &install_plan.strategy {
                InstallStrategy::YeziPortableDir {
                    app_dir,
                    is_upgrade: false,
                    ..
                } => Some(shared_dir.as_deref().unwrap_or(app_dir)),
                InstallStrategy::MacAppBundleSwap {
                    target_parent_dir,
                    existing_bundle: None,
                    ..
                } => Some(target_parent_dir),
                _ => None,
            })?;
        }
        let external_receipt = matches!(&install_plan.strategy, InstallStrategy::ExternalInstaller { kind, .. } if *kind != AssetKind::Deb);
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

        // A fresh install replaces the record; detach any old command entry only
        // after selection, unverified confirmation, download, and planning pass.
        if install_plan.mode == InstallMode::Install {
            if let (Some(app), Some(inst)) = (existing, instance.as_ref()) {
                super::tools::detach_path(state, app, inst)?;
            }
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
                let destination = match shared_dir {
                    Some(dir) => Destination::Shared { dir },
                    None => Destination::Fresh {
                        app_dir: app_dir.clone(),
                    },
                };
                Some((asset_kind.clone(), destination))
            }
            _ if shared_dir.is_some() => {
                return Err("这个安装包不能放进共享目录，请选择便携版".into())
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
                replaces_missing: stale,
                destination,
            };
            let requested_update = req.mode == InstallMode::Update;
            if let Some(app) =
                super::run_blocking(move || deployment.deploy(requested_update)).await??
            {
                return Ok(app);
            }
        }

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
            let access = FileContext::capture(state)?;
            let app_id = detail.core.id.clone();
            let dir = app_dir.clone();
            let old = if *is_upgrade {
                let app = existing.ok_or("没有原安装")?;
                let instance = state.db()?.installation(&app.app_id)?;
                Some((app.clone(), instance.file_proof))
            } else {
                None
            };
            portable_upgrade = super::run_blocking(move || -> AppResult<_> {
                guard.lock_path(&dir)?;
                super::protected::owned(&access, &app_id, &dir)?;
                let files = if let Some((app, proof)) = old {
                    let files = super::protected::Files::current(&app, proof.as_deref())?;
                    if files.root != dir {
                        return Err("原安装目录已变化".into());
                    }
                    Some(files)
                } else if !super::paths::vacant(&dir) {
                    return Err("目标目录已存在，不会替换。重新安装时请选择其他便携父目录，或核对原位置后纳管".into());
                } else {
                    None
                };
                guard.invalidate()?;
                Ok(files)
            }).await??;
            Some(app_dir.clone())
        } else {
            None
        };
        let journal = if install_plan.strategy.reversible_publication() {
            #[cfg(windows)]
            let shortcut = if existing.is_none()
                && matches!(
                    &install_plan.strategy,
                    InstallStrategy::YeziPortableDir {
                        create_shortcut: true,
                        ..
                    }
                ) {
                state
                    .desktop_dir()
                    .map(|dir| (dir, detail.core.name.clone()))
            } else {
                None
            };
            #[cfg(not(windows))]
            let shortcut = None;
            super::review::Previous::for_publication(
                state,
                &detail.core.id,
                existing,
                revision,
                !(existing.is_some() && install_plan.mode == InstallMode::Update),
                shortcut,
            )?
        } else {
            super::review::Previous::new(state, existing)?
        };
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
                    appx_full_name: None,
                    rpm_instance: None,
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
                    requested_update: existing.is_some() && req.mode == InstallMode::Update,
                    sha256: &actual_sha256,
                    asset_name: &asset.name,
                    verifies_download: asset
                        .sha256
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty()),
                    custom_install_dir: req.custom_install_dir.as_deref(),
                    reviewed_destination: req.expected_install_dir.is_some(),
                    portable_upgrade,
                    journal: journal.clone(),
                },
            )
            .await?
        };

        #[cfg(test)]
        state.after_install_publication(&detail.core.id, Path::new(&exec_res.install_path));

        let final_scope = exec_res.override_scope.unwrap_or(install_plan.target_scope);
        let appx = super::capabilities::is_windows_app_package(Path::new(&asset.name));
        let uninstall_command = if appx {
            None
        } else if final_scope == InstallScope::ExternalInplace {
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
        #[cfg(target_os = "linux")]
        let saw_archive = receipt
            .as_ref()
            .is_none_or(|(_, intent)| intent.archive_observed());
        #[cfg(not(target_os = "linux"))]
        let saw_archive = true;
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
            asset_name: if saw_archive {
                asset.name.clone()
            } else {
                String::new()
            },
            asset_sha256: if saw_archive {
                actual_sha256
            } else {
                String::new()
            },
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
        let receipt = if !appx && state.windows_discovery() {
            let app = installed_app.clone();
            super::run_blocking(move || {
                super::leftovers::attest(&before, &app, previous.as_deref())
            })
            .await?
        } else {
            "[]".to_owned()
        };
        #[cfg(any(target_os = "macos", all(unix, test)))]
        let is_bundle = blocking_io::FileAccess::file_supports_bundles(state)
            && (final_scope == InstallScope::MacosApp
                || matches!(
                    install_plan.strategy,
                    InstallStrategy::MacAppBundleSwap { .. }
                ));
        #[cfg(any(target_os = "macos", all(unix, test)))]
        let bundle_proof = if is_bundle {
            let expected = exec_res.image_proof.clone();
            if let Some(seal) = &expected {
                let access = FileContext::capture(state)?;
                let app = installed_app.clone();
                let actual =
                    super::run_blocking(move || super::bundle::prove_for_installer(&access, &app))
                        .await??;
                if &actual != seal {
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
            let path = PathBuf::from(&installed_app.install_path);
            if super::run_blocking(move || single_file::proof(&path)).await?? != *expected {
                return Err("AppImage 落盘后身份变化，请核对".into());
            }
        }
        #[cfg(windows)]
        let official = if !appx && final_scope == InstallScope::SystemInstaller {
            let native = state.windows_discovery();
            let resolve = state.uninstaller_source();
            let app = installed_app.clone();
            super::run_blocking(move || uninstall::official_proof(resolve, native, &app)).await?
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
        #[cfg(windows)]
        let linked = if let Some(publication) = &journal.publication {
            let publication = publication.clone();
            let name = installed_app.app_name.clone();
            super::run_blocking(move || publication.publish_shortcut(&name)).await??
        } else {
            None
        };
        #[cfg(not(windows))]
        let linked: Option<(PathBuf, String)> = None;
        let committed = {
            let db = state.db()?;
            db.durable(|| {
                if db.installation_revision(&installed_app.app_id)?!=revision { return Err(rusqlite::Error::InvalidQuery); }
                let before = super::activity::Before::new(existing.cloned(), revision);
                if external_receipt {
                    before.complete_external(&db, &installed_app)?;
                }
                if let Some(backup)=&exec_res.backup {journal.finish(&db,backup)?;}
                if existing.is_some() && install_plan.mode==InstallMode::Update {
                    managed::record_upgrade(&db, &installed_app)?;
                } else {
                    managed::record_installed(&db, &installed_app)?;
                }
                super::rpm_deployment::bind(&db,&installed_app,revision,exec_res.rpm_instance.as_deref())?;
                super::appx_receipt::bind(&db,&installed_app,revision,exec_res.appx_full_name.as_deref())?;
                if let Some(proof)=&appimage_proof {
                    db.exec_write("UPDATE installation_instances SET layout='appimage',ownership=?3,file_proof=?1 WHERE app_id=?2",rusqlite::params![proof,installed_app.app_id,if final_scope==InstallScope::YeziPortable{"yezi"}else{"external"}])?;
                }
                #[cfg(any(target_os="macos", all(unix, test)))]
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
                if let Some(publication) = &journal.publication {
                    publication.finish(&db, &installed_app, linked.as_ref().map(|(path, proof)| (path.as_path(), proof.as_str())))?;
                }
                if !external_receipt {
                    before.record(&db, &installed_app, req.mode == InstallMode::Update);
                }
                Ok(())
            })
        };
        #[cfg(all(test, target_os = "linux"))]
        if committed.is_ok() {
            super::publication::test_crash_at("after-commit");
        }
        if let Err(error) = committed {
            // An I/O error at COMMIT does not by itself tell us whether
            // SQLite persisted it. Never infer rollback from that error.
            if let Some(publication) = &journal.publication {
                if publication.committed(&installed_app)? {
                    return Ok(installed_app);
                }
            }
            return Err(error.into());
        }
        // The new version is recorded; the parked previous version was only
        // needed to roll back the switch.
        if let Some(backup) = exec_res.backup {
            discard_upgrade_backup(state, backup).await;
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
            requested_update,
            sha256,
            asset_name,
            verifies_download,
            custom_install_dir,
            reviewed_destination,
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
                let access = FileContext::capture(state)?;
                let backup = super::run_blocking(move || -> AppResult<_> {
                    guard.lock_path(&dir)?;
                    super::protected::owned(&access, &app_id, &dir)?;
                    let expected = single_file::proof(&entry)?;
                    guard.invalidate()?;
                    Ok(inplace::overlay_external_dedicated_dir_for_app(
                        &archive,
                        &kind,
                        &dir,
                        &[&repo_clone, &name_clone, &entry_stem],
                        &entry,
                        &expected,
                        env.host,
                        &journal,
                    )?)
                })
                .await??;
                Ok(StrategyExecutionResult {
                    appx_full_name: None,
                    rpm_instance: None,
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
                    // An unmarked archive can contain a macOS bundle. Keep it under
                    // the reviewed plan directory without expanding the path again.
                    let mac_parent = if reviewed_destination {
                        app_dir.clone()
                    } else {
                        let custom = custom_install_dir.map(str::to_owned);
                        super::run_blocking(move || {
                            custom
                                .as_deref()
                                .map(paths::expand_env_path)
                                .unwrap_or_else(platform::macos::default_fresh_macos_apps_dir)
                        })
                        .await?
                    };
                    if let Some(bundle_res) = platform::macos::try_install_app_archive_into(
                        dest_path,
                        asset_kind,
                        &mac_parent,
                        platform::macos::Placement {
                            app_id: app_id.clone(),
                            journal: journal.clone(),
                            old: None,
                            #[cfg(test)]
                            fixture_root: None,
                        },
                    )
                    .await?
                    {
                        return Ok(StrategyExecutionResult {
                            appx_full_name: None,
                            rpm_instance: None,
                            image_proof: bundle_res.proof,
                            backup: bundle_res.backup,
                            install_path: bundle_res.bundle_path.to_string_lossy().into_owned(),
                            override_version: bundle_res.detected_version,
                            override_scope: Some(InstallScope::MacosApp),
                        });
                    }
                }
                #[cfg(not(target_os = "macos"))]
                let _ = (custom_install_dir, reviewed_destination);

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
                    appx_full_name: None,
                    rpm_instance: None,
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
                #[cfg(any(target_os = "macos", all(unix, test)))]
                if blocking_io::FileAccess::file_supports_bundles(state)
                    && env.host.os == DetectedOs::MacOS
                {
                    let old = if let Some(path) = existing_bundle {
                        let access = FileContext::capture(state)?;
                        let (app_id_copy, target) = (app_id.clone(), path.clone());
                        super::run_blocking(move || {
                            super::protected::owned(&access, &app_id_copy, &target)
                        })
                        .await??;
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
                        #[cfg(test)]
                        fixture_root: state.bundle_test_root().map(Path::to_path_buf),
                    };
                    let res = if *source_kind == AssetKind::Dmg {
                        #[cfg(target_os = "macos")]
                        {
                            platform::macos::install_dmg_into(
                                dest_path,
                                Some(target_parent_dir),
                                placement,
                            )
                            .await?
                        }
                        #[cfg(not(target_os = "macos"))]
                        return Err("当前系统不支持挂载 DMG".into());
                    } else {
                        platform::macos::install_app_archive_into(
                            dest_path,
                            source_kind,
                            target_parent_dir,
                            placement,
                        )
                        .await?
                    };
                    return Ok(StrategyExecutionResult {
                        appx_full_name: None,
                        rpm_instance: None,
                        image_proof: res.proof,
                        backup: res.backup,
                        install_path: res.bundle_path.to_string_lossy().into_owned(),
                        override_version: res.detected_version,
                        override_scope: None,
                    });
                }
                let _ = (target_parent_dir, existing_bundle, source_kind);
                Err(format!("非 macOS 平台跳过 .app 安装: {dest_path:?}").into())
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
                    if !*is_upgrade {
                        let dir = dst.parent().ok_or("缺少 AppImage 目标目录")?;
                        blocking_io::lock_owned(state, &app_id, dir, guard.clone()).await?;
                    }
                    blocking_io::lock_owned(state, &app_id, &dst, guard.clone()).await?;
                    let expected = if *is_upgrade {
                        let (instance, old) = {
                            let db = state.db()?;
                            (
                                db.installation(&app_id)?,
                                db.get_installed_app(&app_id)?.ok_or("缺少原安装")?,
                            )
                        };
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
                        reject_package_entry(state, &old).await?;
                        // An AppImage may have replaced itself since it was
                        // bound; ownership and location are what must match.
                        let live = dst.clone();
                        Some(super::run_blocking(move || single_file::proof(&live)).await??)
                    } else {
                        None
                    };
                    let digest = sha256.to_string();
                    let (identity, backup) = super::run_blocking(move || -> AppResult<_> {
                        guard.invalidate()?;
                        Ok(platform::linux::place_appimage(
                            &src,
                            &dst,
                            expected.as_deref(),
                            &digest,
                            &journal,
                        )?)
                    })
                    .await??;
                    Ok(StrategyExecutionResult {
                        appx_full_name: None,
                        rpm_instance: None,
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
                ..
            } => {
                use super::external_check::{FreshBaseline, Receipt};
                // Explicitly selecting an asset may make the planner call this
                // an Install. A previously recorded native product remains bound.
                let appx = super::capabilities::is_windows_app_package(Path::new(asset_name));
                if appx != super::capabilities::is_windows_app_package(dest_path)
                    || (appx && *kind != AssetKind::SetupExe)
                {
                    return Err("Windows 包类型与本地下载不一致，未启动安装器".into());
                }
                if appx
                    && install_plan.mode == InstallMode::Update
                    && state.db()?.get_installed_app(&app_id)?.is_some_and(|old| {
                        old.install_scope != Some(InstallScope::SystemInstaller)
                            || !super::appx_receipt::is_installed(&old)
                    })
                {
                    return Err("现有记录不是可核对的 Windows 应用包，未启动安装器".into());
                }
                let stored = if existing_install_path.is_none()
                    && (appx || matches!(kind, AssetKind::Pkg | AssetKind::Rpm | AssetKind::Msi))
                {
                    state
                        .db()?
                        .get_installed_app(&app_id)?
                        .filter(|app| {
                            (app.install_method == kind.as_str()
                                || (appx && super::appx_receipt::is_installed(app)))
                                && !app.install_path.is_empty()
                        })
                        .map(|app| PathBuf::from(app.install_path))
                } else {
                    None
                };
                let bound = existing_install_path.as_deref().or(stored.as_deref());
                let release = &detail.core.latest_version;
                let reader = env.external_evidence;

                #[cfg(windows)]
                if appx || *kind == AssetKind::Msi {
                    let (source, digest) = (dest_path.to_owned(), sha256.to_owned());
                    super::run_blocking(move || {
                        super::leftovers::verify_downloaded(&source, &digest)
                    })
                    .await??;
                }
                // The same sealed bytes define the expected package and reach the OS.
                #[cfg(target_os = "linux")]
                let sealed_rpm = if *kind == AssetKind::Rpm {
                    let (source, digest) = (dest_path.to_owned(), sha256.to_owned());
                    Some(
                        super::run_blocking(move || super::deb::sealed_package(&source, &digest))
                            .await??,
                    )
                } else {
                    None
                };
                #[cfg(target_os = "linux")]
                let dest_path = sealed_rpm.as_ref().map_or(dest_path, |(_, p)| p.as_path());
                let native_package = appx || matches!(kind, AssetKind::Pkg | AssetKind::Rpm);
                // Snapshot before launch (the first durable receipt owns this evidence).
                let bound_before = if let Some(path) = bound {
                    observe_program(path.to_owned(), &app_name, &app_id, reader).await?
                } else {
                    None
                };
                let fresh_before = if bound.is_none() || native_package || *kind == AssetKind::Msi {
                    let installer = dest_path.to_owned();
                    let kind = kind.clone();
                    let name = app_name.clone();
                    let id = app_id.clone();
                    super::run_blocking(move || {
                        let expected = (reader.installer)(&installer, &kind)?;
                        let entries = candidate_entries(reader, &expected, &name, &id)?;
                        Some(FreshBaseline { expected, entries })
                    })
                    .await?
                } else {
                    None
                };
                let located_before = if appx {
                    None
                } else {
                    let (name, id) = (app_name.clone(), app_id.clone());
                    super::run_blocking(move || {
                        let paths = (reader.located)(&name, &id)?;
                        (paths.len() <= 128).then(|| {
                            paths
                                .iter()
                                .filter_map(|p| program_entry(p, &name, &id))
                                .collect()
                        })
                    })
                    .await?
                };
                let (mut check, replay) = Receipt::prepare(
                    state,
                    &app_id,
                    &app_name,
                    release,
                    requested_update,
                    bound,
                    bound_before,
                    fresh_before,
                    sha256,
                    super::external_check::ExternalAsset {
                        located_before,
                        name: asset_name.to_owned(),
                        method: install_plan.target_method.clone(),
                        verifies_download,
                        attempt: super::downloader_http::attempt_id(),
                    },
                    revision,
                )?;
                if !replay && *kind == AssetKind::Rpm {
                    let expected = check.fresh_before.as_ref().map(|b| &b.expected);
                    if !expected.is_some_and(|e| {
                        e.native_stamp.is_some()
                            && (bound.is_none()
                                || check.bound_before.as_ref().is_some_and(|old| {
                                    old.native_stamp.is_some() && e.matches(&old.identity)
                                }))
                    }) {
                        let error =
                            AppError::new("安装包与现有程序的系统身份无法匹配，未启动安装器");
                        check.returned(state, &error)?;
                        return Err(error);
                    }
                }
                if !replay {
                    #[cfg(windows)]
                    if !appx && *kind == AssetKind::SetupExe {
                        let source = dest_path.to_path_buf();
                        let digest = sha256.to_owned();
                        if let Err(err) = super::run_blocking(move || {
                            super::leftovers::verify_downloaded(&source, &digest)
                        })
                        .await?
                        {
                            let err = crate::AppError::from(err);
                            check.returned(state, &err)?;
                            return Err(err);
                        }
                    }

                    if let Err(error) = (env.run_external_installer)(dest_path, kind, &app_id).await
                    {
                        check.returned(state, &error)?;
                        return Err(error);
                    }
                    check.exited_successfully(state)?;
                }

                // The installer exited successfully. Prefer exact product evidence;
                // otherwise accept any located entry (scanner, registry, original
                // path). Only a run that leaves no executable entry stays pending.
                let mut confirmed = None;
                for delay in [0, 2500] {
                    if delay != 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                    }
                    confirmed = super::external_check::locate(&check, reader, !replay).await?;
                    if confirmed.is_some() {
                        break;
                    }
                }
                let verified = confirmed.ok_or_else(|| check.pending_error())?;
                let kept_old = bound.filter(|old| {
                    !appx && super::external_check::same_existing_executable(old, &verified.entry)
                });
                if kept_old.is_none() {
                    let guard = super::coordination::current_guard().ok_or("缺少安装锁")?;
                    blocking_io::lock_owned(state, &app_id, &verified.entry, guard).await?;
                }
                let install_path = kept_old
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| {
                        yezi_model::path_utils::strip_verbatim_drive(verified.entry.clone())
                            .to_string_lossy()
                            .into_owned()
                    });
                Ok(StrategyExecutionResult {
                    appx_full_name: verified.native_stamp.filter(|_| appx),
                    rpm_instance: verified.rpm_instance,
                    image_proof: None,
                    backup: None,
                    install_path,
                    override_version: verified.version,
                    override_scope: None,
                })
            }
        }
    }
}

async fn standalone_candidate(state: &dyn InstallerHost, app: &InstalledApp) -> AppResult<bool> {
    let access = FileContext::capture(state)?;
    let app = app.clone();
    super::run_blocking(move || super::tools::standalone_candidate(&access, &app)).await?
}

async fn reject_package_entry(state: &dyn InstallerHost, app: &InstalledApp) -> AppResult<()> {
    let access = FileContext::capture(state)?;
    let app = app.clone();
    super::run_blocking(move || super::tools::reject_package_entry(&access, &app)).await?
}

/// Recheck pending system installs locally before projecting the installed list.
#[doc(hidden)]
pub async fn recheck_pending_external(
    state: &dyn InstallerHost,
    reader: ExternalEvidenceReader,
) -> AppResult<()> {
    super::external_check::reconcile(state, reader).await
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
    /// The app's record is hidden because inventory found its program missing.
    stale: bool,
    effective_mode: InstallMode,
    existing: Option<&'a InstalledApp>,
    existing_layout: &'a InstalledLayout,
    portable_dir: Option<&'a str>,
    shared_dir: Option<PathBuf>,
}

struct ExecutionOptions<'a> {
    revision: i64,
    requested_update: bool,
    sha256: &'a str,
    asset_name: &'a str,
    verifies_download: bool,
    custom_install_dir: Option<&'a str>,
    reviewed_destination: bool,
    portable_upgrade: Option<super::protected::Files>,
    journal: super::review::Previous,
}

struct StrategyExecutionResult {
    appx_full_name: Option<String>,
    rpm_instance: Option<String>,
    image_proof: Option<String>,
    backup: Option<PathBuf>,
    install_path: String,
    override_version: Option<String>,
    override_scope: Option<InstallScope>,
}

pub(super) fn matches_release(version: Option<&str>, release: &str) -> bool {
    fn numeric(raw: &str) -> Option<Vec<u16>> {
        let raw = raw.trim();
        let raw = raw.strip_prefix(['v', 'V']).unwrap_or(raw);
        let mut values: Vec<u16> = raw
            .split('.')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        if values.len() > 4 {
            return None;
        }
        while values.len() > 1 && values.last() == Some(&0) {
            values.pop();
        }
        Some(values)
    }
    version.is_some_and(|v| {
        !v.trim().is_empty()
            && (yezi_scanner::version::same_version(v, release)
                || numeric(v)
                    .zip(numeric(release))
                    .is_some_and(|(a, b)| a == b))
    })
}

pub(super) fn program_entry(path: &Path, name: &str, id: &str) -> Option<PathBuf> {
    if std::fs::symlink_metadata(path).ok()?.is_symlink() {
        return None;
    }
    let entry = managed::program_entry(path, name, id).ok()??;
    if !std::fs::symlink_metadata(&entry).ok()?.is_file() {
        return None;
    }
    super::paths::canonical(&entry).ok()
}

pub(super) fn program_evidence(
    entry: &Path,
    reader: ExternalEvidenceReader,
) -> Option<super::external_check::Program> {
    let meta = std::fs::symlink_metadata(entry).ok()?;
    if !meta.is_file() || super::paths::canonical(entry).ok()? != entry {
        return None;
    }
    let observed = (reader.program)(entry)?;
    let (size, digest) = super::downloader_progress::sha256_of_file_blocking(entry).ok()?;
    let after = std::fs::symlink_metadata(entry).ok()?;
    (after.is_file()
        && size > 0
        && size == meta.len()
        && size == after.len()
        && meta.modified().ok()? == after.modified().ok()?
        && super::paths::canonical(entry).ok()? == entry)
        .then_some(super::external_check::Program {
            native_stamp: observed.native_stamp,
            rpm_instance: observed.rpm_instance,
            msi_registration: observed.msi_registration,
            entry: entry.to_owned(),
            sha256: digest,
            identity: observed.identity,
            version: observed.version,
        })
}

pub(super) async fn observe_program(
    path: PathBuf,
    name: &str,
    id: &str,
    reader: ExternalEvidenceReader,
) -> AppResult<Option<super::external_check::Program>> {
    let (name, id) = (name.to_owned(), id.to_owned());
    super::run_blocking(move || {
        let entry = program_entry(&path, &name, &id)?;
        program_evidence(&entry, reader)
    })
    .await
}

/// Best effort: a previous version still held open (a running old process)
/// stays listed in the uninstall history and can be removed later.
async fn discard_upgrade_backup(state: &dyn InstallerHost, backup: PathBuf) {
    let path = backup.clone();
    match super::run_blocking(move || super::protected::discard_previous(&path)).await {
        Ok(Ok(())) => {
            let Some(raw) = backup.to_str() else { return };
            if let Ok(db) = state.db() {
                let _ = db.exec_write(
                    "DELETE FROM uninstall_history WHERE kind='previous'
                     AND json_extract(detail,'$.backup')=?1",
                    [raw],
                );
            }
        }
        Ok(Err(error)) => log::warn!(
            target: "installer",
            "previous version {} not removed: {error}",
            backup.display()
        ),
        Err(error) => log::warn!(target: "installer", "previous version cleanup: {error}"),
    }
}

pub(super) fn candidate_entries(
    reader: ExternalEvidenceReader,
    expected: &ExpectedProduct,
    name: &str,
    id: &str,
) -> Option<Vec<PathBuf>> {
    let paths = (reader.candidates)(expected)?;
    if paths.len() > 128 {
        return None;
    }
    let mut entries = Vec::new();
    for candidate in paths {
        let entry = program_entry(&candidate, name, id)?;
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    Some(entries)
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

async fn run_external_installer(
    installer_path: &Path,
    kind: &AssetKind,
    app_id: &str,
) -> AppResult<()> {
    if super::capabilities::is_windows_app_package(installer_path) {
        #[cfg(windows)]
        if kind == &AssetKind::SetupExe
            && installer_path.is_absolute()
            && super::leftovers::is_local_path(installer_path.to_str().unwrap_or(""))
        {
            use platform::windows::appx_native::RequestError;
            // Prefer the in-process deployment request; when its preconditions
            // are not met, the system App Installer handles the package itself.
            if platform::windows::appx_native::available() {
                let url = reqwest::Url::from_file_path(installer_path)
                    .map_err(|_| AppError::new("无法生成本地 Windows 应用包地址"))?;
                if url.scheme() == "file" && url.host().is_none() {
                    match super::run_blocking(move || {
                        platform::windows::appx_native::request(url.as_str())
                    })
                    .await?
                    {
                        Ok(()) => return Ok(()),
                        Err(RequestError::Cancelled) => {
                            return Err(AppError::AuthorizationCancelled)
                        }
                        Err(RequestError::Unknown) => {
                            return Err(AppError::InstallNeedsVerification)
                        }
                        Err(RequestError::NotStarted(reason) | RequestError::Rejected(reason)) => {
                            log::info!(
                                target: "installer",
                                "package deployment request unavailable ({reason}); opening App Installer"
                            );
                        }
                    }
                }
            }
            return platform::windows::open_app_package(installer_path).await;
        }
        return Err(super::capabilities::WINDOWS_APP_INSTALLER_REQUIRED.into());
    }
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
                platform::windows::install_setup_exe(installer_path).await?
            }
            #[cfg(not(target_os = "windows"))]
            {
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
    fn installer_evidence_uses_the_program_not_its_parent_directory() {
        use super::{
            program_entry, program_evidence, ExternalEvidenceReader, ProductIdentity,
            ProgramEvidence,
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tool.exe");
        let reader = ExternalEvidenceReader {
            #[cfg(target_os = "linux")]
            rpm_inventory: |_| None,
            program: |_| {
                Some(ProgramEvidence {
                    msi_registration: None,
                    rpm_instance: None,
                    native_stamp: None,
                    identity: ProductIdentity {
                        product: "tool".into(),
                        publisher: "publisher".into(),
                        component: "main".into(),
                    },
                    version: None,
                })
            },
            ..ExternalEvidenceReader::default()
        };
        let capture = |path| {
            program_entry(path, "Tool", "owner/tool")
                .and_then(|entry| program_evidence(&entry, reader))
        };
        assert!(capture(dir.path()).is_none());
        std::fs::write(&file, b"v1").unwrap();
        let before = capture(dir.path()).unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"unrelated change").unwrap();
        assert_eq!(capture(dir.path()).unwrap().sha256, before.sha256);
        assert_eq!(capture(&file).unwrap().entry, before.entry);
        // The located program is recorded in the form the registry and the
        // user see, never as `\\?\C:\...`.
        assert!(!before.entry.to_string_lossy().starts_with(r"\\?\"));
        assert_eq!(before.entry, super::super::paths::canonical(&file).unwrap());
        assert_eq!(capture(&file).unwrap().sha256, before.sha256);
        std::fs::write(&file, b"v1").unwrap();
        assert_eq!(
            capture(dir.path()).unwrap().sha256,
            before.sha256,
            "rewriting unchanged bytes is not installation evidence"
        );
        std::fs::write(&file, b"v2").unwrap();
        let after = capture(dir.path()).unwrap();
        assert_ne!(after.sha256, before.sha256);
        assert_eq!(after.identity, before.identity);
    }

    #[tokio::test]
    async fn win32_runner_rejects_download_only_app_package_before_platform_dispatch() {
        use crate::installer::AssetKind;
        use std::path::Path;
        let error = super::run_external_installer(
            Path::new("Example.msix"),
            &AssetKind::SetupExe,
            "owner/example",
        )
        .await
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            super::super::capabilities::WINDOWS_APP_INSTALLER_REQUIRED
        );
    }

    #[test]
    fn msix_package_paths_are_detected_case_insensitively() {
        assert!(super::super::capabilities::is_windows_app_package(
            std::path::Path::new("App.msix")
        ));
        assert!(super::super::capabilities::is_windows_app_package(
            std::path::Path::new("App.MSIXBUNDLE")
        ));
        assert!(!super::super::capabilities::is_windows_app_package(
            std::path::Path::new("App-Setup.exe")
        ));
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

#[cfg(all(test, target_os = "linux"))]
#[path = "publication_engine_tests.rs"]
mod publication_engine_tests;
