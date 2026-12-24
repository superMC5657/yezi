use super::blocking_io::FileContext;
use super::leftovers::Outcome;
#[cfg(test)]
use super::paths::is_owned_portable_dir;
use super::paths::resolve_owned_portable_dirs;
use super::plan;

use super::InstallScope;
use super::InstallerHost;
use crate::AppResult;
use std::path::Path;
use yezi_model::models::InstalledApp;

/// 卸载命令行参数分词（轻量 argv）：空白分隔；双引号在任意位置开闭引用段，
/// 单引号仅在词首开启引用段，词中撇号（`O'Brien`）按字面保留。
fn split_command_args(s: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut has_token = false;
    let mut in_double = false;
    let mut in_single = false;
    for c in s.chars() {
        if in_double {
            if c == '"' {
                in_double = false;
            } else {
                cur.push(c);
            }
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            } else {
                cur.push(c);
            }
            continue;
        }
        match c {
            '"' => {
                in_double = true;
                has_token = true;
            }
            '\'' if !has_token => {
                in_single = true;
                has_token = true;
            }
            c if c.is_whitespace() => {
                if has_token {
                    args.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(cur);
    }
    args
}

const EXECUTABLE_SUFFIXES: &[&str] = &[".exe", ".bat", ".cmd", ".msi", ".com", ".lnk"];

/// 智能拆分 Windows 卸载命令行为 `(可执行文件路径, 参数列表)`。
pub fn parse_uninstaller_command(cmd: &str) -> (String, Vec<String>) {
    let trimmed = cmd.trim();
    if let Some(stripped) = trimmed.strip_prefix('"') {
        if let Some(end_idx) = stripped.find('"') {
            let exe = stripped[..end_idx].to_string();
            let args = split_command_args(&stripped[end_idx + 1..]);
            return (exe, args);
        }
    }

    let lower = trimmed.to_lowercase();
    if lower.starts_with("msiexec") {
        if let Some(space_idx) = trimmed.find(' ') {
            let exe = trimmed[..space_idx].to_string();
            let args = split_command_args(&trimmed[space_idx..]);
            return (exe, args);
        }
    }

    if !trimmed.contains(' ') || Path::new(trimmed).is_file() {
        return (trimmed.to_string(), Vec::new());
    }
    let breakpoints: Vec<usize> = trimmed.match_indices(' ').map(|(i, _)| i).collect();
    let split_at = |idx: usize| {
        (
            trimmed[..idx].to_string(),
            split_command_args(&trimmed[idx..]),
        )
    };
    for &idx in &breakpoints {
        let prefix = &trimmed[..idx];
        let prefix_lower = prefix.to_lowercase();
        if EXECUTABLE_SUFFIXES
            .iter()
            .any(|s| prefix_lower.ends_with(s))
            && Path::new(prefix).is_file()
        {
            return split_at(idx);
        }
    }
    for &idx in &breakpoints {
        if Path::new(&trimmed[..idx]).is_file() {
            return split_at(idx);
        }
    }

    (trimmed.to_string(), Vec::new())
}

pub(crate) fn is_safe_owned_dir_for_removal(owned_dir: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(owned_dir) else {
        return false;
    };
    // The directory itself must not be a symlink or junction; OneDrive cloud
    // placeholders, WOF compression and relocated ancestors are allowed.
    #[cfg(windows)]
    if super::leftovers::is_name_surrogate_path(owned_dir).unwrap_or(true) {
        return false;
    }
    if !meta.file_type().is_dir() {
        return false;
    }
    let Some(parent) = owned_dir.parent() else {
        return false;
    };
    let Ok(canon_owned) = std::fs::canonicalize(owned_dir) else {
        return false;
    };
    let Ok(canon_parent) = std::fs::canonicalize(parent) else {
        return false;
    };
    canon_owned != canon_parent && canon_owned.starts_with(&canon_parent)
}

/// 清理自有便携目录（仅命中 `owned_dirs` 时整目录删除，否则不动外部文件）。
#[cfg(test)]
pub(crate) fn cleanup_portable_path_in(
    install_path: &std::path::Path,
    owned_dirs: &[std::path::PathBuf],
) -> Result<(), String> {
    let dir = if install_path.is_file() {
        install_path.parent()
    } else if install_path.is_dir() {
        Some(install_path)
    } else {
        None
    };
    if let Some(d) = dir {
        if d.exists() {
            if let Some(matched_owned) = owned_dirs
                .iter()
                .find(|owned| owned.exists() && is_owned_portable_dir(d, owned))
            {
                if is_safe_owned_dir_for_removal(matched_owned) {
                    std::fs::remove_dir_all(matched_owned).map_err(|e| {
                        format!("清理便携目录失败 ({}): {}", matched_owned.display(), e)
                    })?;
                } else {
                    return Err(format!(
                        "拒绝清理不安全的便携目录路径: {}",
                        matched_owned.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
struct Official {
    registration: Option<super::paths::Registration>,
    executable: String,
    arguments: Vec<String>,
    exe_proof: String,
}

#[cfg(windows)]
impl Official {
    /// Human-readable command shown in the uninstall confirmation preview.
    fn display_command(&self) -> String {
        if self.arguments.is_empty() {
            self.executable.clone()
        } else {
            format!("{} {}", self.executable, self.arguments.join(" "))
        }
    }
}

#[cfg(windows)]
#[derive(serde::Serialize, serde::Deserialize)]
struct Link {
    path: std::path::PathBuf,
    proof: String,
}

#[cfg(windows)]
#[derive(serde::Serialize, serde::Deserialize)]
struct WindowsBinding {
    official: Option<Official>,
    link: Option<Link>,
}

#[cfg(windows)]
fn resolve_official_registration(
    lookup: Option<Result<super::paths::Registration, super::paths::RegistrationError>>,
    resolve: super::UninstallerSource,
    app: &InstalledApp,
    cached: Option<&str>,
) -> Result<(Option<super::paths::Registration>, String), String> {
    match lookup {
        Some(Ok(row)) => {
            let cmd = row.command().to_owned();
            Ok((Some(row), cmd))
        }
        // Contradictory live registration (e.g. MSI ProductCode mismatch) must
        // never be bypassed by a cached command.
        Some(Err(super::paths::RegistrationError::Contradictory(e))) => Err(e),
        Some(Err(super::paths::RegistrationError::NotFound(e))) => {
            Ok((None, cached.ok_or(e)?.to_owned()))
        }
        None => Ok((
            None,
            resolve(&app.app_name, &app.app_id, &app.install_path, cached)
                .ok_or("未找到唯一匹配的官方卸载程序，请手动卸载或选择「从列表移除」")?,
        )),
    }
}

#[cfg(windows)]
fn identify_official(
    resolve: super::UninstallerSource,
    native: bool,
    app: &InstalledApp,
) -> Result<Official, String> {
    if super::appx_receipt::is_installed(app) {
        return Err(APP_PACKAGE.into());
    }
    // The live registration decides; a recorded command is the fallback for
    // imports whose registration cannot be matched to the program path.
    let cached = app
        .uninstall_command
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty());
    let (registration, cmd) = resolve_official_registration(
        native.then(|| super::paths::Registration::current(app)),
        resolve,
        app,
        cached,
    )?;
    if cmd.chars().any(char::is_control) || !cmd.matches('"').count().is_multiple_of(2) {
        return Err("官方卸载命令格式无效".into());
    }
    let uninstaller_cmd = cmd.as_str();
    let (mut executable, arguments) = parse_uninstaller_command(uninstaller_cmd);
    let system_msiexec = matches!(
        executable.to_ascii_lowercase().as_str(),
        "msiexec" | "msiexec.exe"
    );
    if system_msiexec {
        super::platform::windows::msi_product(&arguments).ok_or("无法核实 MSI 产品代码")?;
        executable = super::platform::windows::system_dir()?
            .join("msiexec.exe")
            .to_str()
            .ok_or("无效系统路径")?
            .into();
    } else if !Path::new(&executable).is_absolute()
        || !executable.to_ascii_lowercase().ends_with(".exe")
        || Path::new(&executable)
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("msiexec.exe"))
    {
        return Err("官方卸载程序必须是唯一的本地应用程序".into());
    }
    // System32 binaries are hard links into the component store; the
    // system's own msiexec is identified by its location, not its bytes.
    let exe_proof = if system_msiexec {
        SYSTEM_MSIEXEC.to_owned()
    } else {
        super::leftovers::file_proof(Path::new(&executable)).map_err(|e| e.to_string())?
    };
    Ok(Official {
        registration,
        executable,
        arguments,
        exe_proof,
    })
}

#[cfg(windows)]
fn official_binding_digest(plan: &Official) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(plan).map_err(|e| e.to_string())?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

/// Record a native registration and both file identities when installation
/// succeeds. Neither cached commands nor the first uninstall preview mint
/// ownership for a legacy application.
#[cfg(windows)]
pub(super) fn official_proof(
    resolve: super::UninstallerSource,
    native: bool,
    app: &InstalledApp,
) -> Option<String> {
    if !native {
        return None;
    }
    let plan = identify_official(resolve, true, app).ok()?;
    official_binding_digest(&plan).ok()
}

#[cfg(windows)]
fn verified_link(
    path: std::path::PathBuf,
    target: &str,
    proof: String,
    desktop: &Path,
) -> Option<Link> {
    if path.parent() != Some(desktop)
        || !path.extension()?.eq_ignore_ascii_case("lnk")
        || super::single_file::proof(&path).ok()? != proof
        || yezi_scanner::AppScanner::resolve_lnk_target(&path)?
            .canonicalize()
            .ok()?
            != Path::new(target).canonicalize().ok()?
        || super::single_file::proof(&path).ok()? != proof
    {
        return None;
    }
    Some(Link { path, proof })
}

#[cfg(windows)]
async fn windows_binding(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    instance: &yezi_db::lifecycle::Installation,
    scope: InstallScope,
) -> AppResult<(Option<String>, String)> {
    use rusqlite::OptionalExtension;
    let guard = super::coordination::current_guard().ok_or("缺少卸载锁")?;
    let official = if instance.layout != "single_file"
        && matches!(
            scope,
            InstallScope::SystemInstaller | InstallScope::ExternalInplace
        ) {
        // Imports, older installations and self-updated programs have no
        // matching receipt. The live uninstaller is shown in the preview and
        // runs only after the user confirms it.
        let resolve = state.uninstaller_source();
        let row = app.clone();
        let native = state.windows_discovery();
        let plan = super::run_blocking(move || identify_official(resolve, native, &row)).await??;
        let guard = guard.clone();
        let plan = super::run_blocking(move || -> AppResult<_> {
            if let Some(registration) = &plan.registration {
                guard.lock_registry(&registration.resource())?;
            }
            if let Some(product) = super::platform::windows::msi_product(&plan.arguments) {
                guard.lock_package(product)?;
            }
            guard.lock_path(Path::new(&plan.executable))?;
            Ok(plan)
        })
        .await??;
        Some(plan)
    } else {
        None
    };
    let saved: Option<(String, String)> = state
        .db()?
        .conn()
        .query_row(
            "SELECT path,proof FROM desktop_shortcuts WHERE installation_id=?1 AND target=?2",
            rusqlite::params![instance.installation_id, app.install_path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let link = match (saved, state.desktop_dir()) {
        (Some((path, proof)), Some(desktop)) => {
            let target = app.install_path.clone();
            super::run_blocking(move || verified_link(path.into(), &target, proof, &desktop))
                .await?
        }
        _ => None,
    };
    if let Some(link) = &link {
        let path = link.path.clone();
        super::run_blocking(move || guard.lock_path(&path)).await??;
    }
    let uninstaller = official.as_ref().map(Official::display_command);
    let binding = serde_json::to_string(&WindowsBinding { official, link })?;
    Ok((uninstaller, binding))
}

#[cfg(windows)]
async fn cleanup_desktop_shortcuts(binding: &str) -> AppResult<()> {
    if binding.is_empty() {
        return Ok(());
    }
    let Some(link) = serde_json::from_str::<WindowsBinding>(binding)?.link else {
        return Ok(());
    };
    // Only the exact link YeZi created (bytes and file identity) is deleted.
    super::run_blocking(move || -> AppResult<()> {
        if super::single_file::proof(&link.path)? != link.proof {
            return Err("桌面快捷方式已被修改，未删除".into());
        }
        super::protected::remove_file(&link.path)?;
        Ok(())
    })
    .await?
}

#[cfg(windows)]
fn execute_uninstallation_inner(
    row: InstalledApp,
    plan: Official,
    started: &mut bool,
) -> Result<bool, String> {
    // `windows_binding` + `reviews.claim` just verified the live registration
    // and uninstaller under the exclusive app lock; pin the confirmed
    // uninstaller binary itself right across `CreateProcessW`.
    let main = Path::new(&row.install_path);
    let pins = if plan.exe_proof != SYSTEM_MSIEXEC {
        super::leftovers::pin_program(Path::new(&plan.executable), &plan.exe_proof)
            .map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    if !super::platform::windows::uninstall(&plan.executable, &plan.arguments, main, pins, started)?
    {
        return Ok(false);
    }
    // Inno Setup and NSIS finish by deleting files from a detached copy, and
    // the registration can disappear a moment after the process exits.
    let gone = || -> Result<bool, String> {
        Ok(!fs_present(main)?
            || plan
                .registration
                .as_ref()
                .is_some_and(|r| r.confirm_absent().is_ok()))
    };
    for _ in 0..UNINSTALL_SETTLE_POLLS {
        if gone()? {
            return Ok(true);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    if gone()? {
        return Ok(true);
    }
    // A clean exit that removed nothing: the wizard was left without removing.
    Ok(false)
}

#[cfg(windows)]
const SYSTEM_MSIEXEC: &str = "system32:msiexec.exe";

#[cfg(windows)]
const UNINSTALL_SETTLE_POLLS: u32 = if cfg!(test) { 2 } else { 20 };

#[cfg(windows)]
fn fs_present(path: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("无法确认卸载结果：{e}")),
    }
}

/// Windows removes app packages itself; YeZi offers Settings or list removal.
pub(super) const APP_PACKAGE: &str =
    "此应用包由 Windows 管理，请在「Windows 设置 › 应用」中卸载，或选择「从列表移除」";

#[cfg(any(windows, test))]
fn official_completion(
    started_or_unknown: bool,
    result: Result<bool, String>,
    review: &mut Option<String>,
) -> Result<bool, String> {
    match result {
        Err(e) if started_or_unknown => {
            *review = Some(format!(
                "{e}。已保留安装记录；可重新检查卸载结果，或选择「从列表移除」"
            ));
            Ok(false)
        }
        result => result,
    }
}

#[test]
fn ambiguous_official_completion_requests_refresh_instead_of_replay() {
    let mut review = None;
    assert!(official_completion(false, Err("启动被拒绝".into()), &mut review).is_err());
    use super::platform::windows::uninstall_result;
    let denied = uninstall_result(Err(1223), true, true);
    assert!(!official_completion(false, denied, &mut review).unwrap());
    assert!(review.is_none());
    // A cancelled wizard is a plain cancellation, never a pending review.
    for code in [1602, 1223] {
        for present in [true, false] {
            let mut review = None;
            let status = uninstall_result(Ok(code), true, present);
            assert!(!official_completion(true, status, &mut review).unwrap());
            assert!(review.is_none());
        }
    }
    let mut review = None;
    let failed = uninstall_result(Ok(1603), true, true);
    assert!(!official_completion(true, failed, &mut review).unwrap());
    assert!(review.unwrap().contains("从列表移除"));
    for msg in ["超时", "1603", "主程序仍存在", "注册项未移除"] {
        let mut review = None;
        assert!(!official_completion(true, Err(msg.into()), &mut review).unwrap());
        assert!(review.unwrap().contains(msg));
    }
}

async fn run_official_uninstaller(
    app: &InstalledApp,
    binding: &str,
    review: &mut Option<String>,
) -> Result<bool, String> {
    #[cfg(windows)]
    {
        let plan = serde_json::from_str::<WindowsBinding>(binding)
            .map_err(|e| e.to_string())?
            .official
            .ok_or("缺少官方卸载入口凭据")?;
        let row = app.clone();
        // A timed-out waiter cannot release the install lock. run_blocking
        // retains the guard until this exact job and its children have exited.
        let task = super::run_blocking(move || {
            let mut started = false;
            let result = execute_uninstallation_inner(row, plan, &mut started);
            (started, result)
        });
        let (started_or_unknown, result) =
            match tokio::time::timeout(std::time::Duration::from_secs(600), task).await {
                Err(_) => (true, Err("等待卸载超时".into())),
                Ok(Err(e)) => (true, Err(e.to_string())),
                Ok(Ok(pair)) => pair,
            };
        official_completion(started_or_unknown, result, review)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, binding, review);
        Err("未找到可靠的官方卸载程序，请使用原系统包管理器处理，或选择「从列表移除」".into())
    }
}

pub(super) async fn uninstall_app_by_scope(
    state: &dyn InstallerHost,
    app_id: &str,
    token: Option<String>,
    purge: bool,
) -> AppResult<(Outcome, String)> {
    let (app, instance, custom_portable_dir) = {
        let db = state.db()?;
        let app = db
            .get_installed_app(app_id)?
            .ok_or("应用已不在已安装列表，请刷新后重试")?;
        if super::appx_receipt::is_installed(&app) {
            return Err(APP_PACKAGE.into());
        }
        if app.is_self_managed() {
            return Err(super::SELF_MANAGED_UNINSTALL.into());
        }
        let instance = db.installation(app_id)?;
        (app, instance, db.get_setting("portable_dir")?)
    };
    let scope = if let Some(scope) = app.install_scope {
        scope
    } else {
        let app = app.clone();
        super::run_blocking(move || {
            let dirs = resolve_owned_portable_dirs(&app.app_id, custom_portable_dir.as_deref());
            plan::infer_legacy_scope(&app, &dirs)
        })
        .await?
    };

    if cfg!(target_os = "linux")
        && scope == InstallScope::YeziPortable
        && Path::new(&app.install_path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("appimage"))
        && (instance.layout != "appimage"
            || instance.ownership != "yezi"
            || instance.file_proof.is_none())
    {
        return Err(
            "缺少自管 AppImage 安装凭据。请保留原文件，选择「从列表移除」，再重新扫描并绑定更新。"
                .into(),
        );
    }

    let guard = super::coordination::current_guard().ok_or("缺少安装操作锁")?;
    let (single, directory) = {
        let access = FileContext::capture(state)?;
        let (app, instance, guard) = (app.clone(), instance.clone(), guard.clone());
        super::run_blocking(move || -> AppResult<_> {
            let single = if instance.removal_grant.is_some()
                || matches!(instance.layout.as_str(), "single_file" | "appimage")
            {
                Some(super::tools::removal_files(&access, &app, &instance)?)
            } else {
                None
            };
            // An installation from before file receipts is accepted at its own
            // manifest-bearing YeZi directory; the preview still asks first.
            let receiptless = scope == InstallScope::YeziPortable
                && single.is_none()
                && instance.layout == "unknown"
                && instance.file_proof.is_none()
                && super::protected::receiptless_root(&app).is_some();
            let directory = if instance.layout == "directory" || receiptless {
                let files = super::protected::Files::listed(&app, instance.file_proof.as_deref())?;
                guard.lock_path(&files.root)?;
                super::protected::owned(&access, &app.app_id, &files.root)?;
                Some(files)
            } else {
                None
            };
            guard.lock_installed(&app)?;
            #[cfg(target_os = "macos")]
            if scope == InstallScope::MacosApp
                && (instance.layout != "bundle"
                    || instance.ownership != "yezi"
                    || !match &instance.file_proof {
                        Some(proof) => super::bundle::matches(&app, proof)?,
                        None => false,
                    })
            {
                return Err(
                    "应用包缺少原安装凭据，或已换成另一个 Bundle Identifier 的应用，请手动核对"
                        .into(),
                );
            }
            Ok((single, directory))
        })
        .await??
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let (package, uninstaller, binding): (Option<String>, Option<String>, String) =
        (None, None, String::new());
    #[cfg(windows)]
    let (package, uninstaller, binding): (Option<String>, Option<String>, String) =
        if single.is_some() || scope == InstallScope::NodePm {
            (None, None, String::new())
        } else {
            let (uninstaller, binding) = windows_binding(state, &app, &instance, scope).await?;
            (None, uninstaller, binding)
        };
    #[cfg(target_os = "linux")]
    let owner = if matches!(
        scope,
        InstallScope::ExternalInplace | InstallScope::SystemInstaller
    ) && app.install_method.eq_ignore_ascii_case("system_import")
    {
        let probe = state.package_probe();
        let path = app.install_path.clone();
        super::run_blocking(move || probe(&path)).await?
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    if owner == Some(None) {
        return Err("系统包管理器归属不明确，请在原系统软件包管理器中核对。".into());
    }
    // An RPM erase is bound to the package that owns the program now; rpm
    // itself refuses one that would break another installed package.
    #[cfg(target_os = "linux")]
    let rpm = single.is_none()
        && matches!(
            scope,
            InstallScope::ExternalInplace | InstallScope::SystemInstaller
        )
        && (app.install_method.eq_ignore_ascii_case("rpm")
            || matches!(owner, Some(Some(super::AssetKind::Rpm))));
    #[cfg(target_os = "linux")]
    let deb = !rpm
        && single.is_none()
        && matches!(
            scope,
            InstallScope::ExternalInplace | InstallScope::SystemInstaller
        )
        && (app.install_method.eq_ignore_ascii_case("deb")
            || app.install_method.eq_ignore_ascii_case("system_import"));
    #[cfg(target_os = "linux")]
    let (package, uninstaller, package_lock, binding) = if rpm {
        if purge {
            return Err("RPM 软件包的配置请在系统软件包管理器中清除".into());
        }
        let target = super::platform::linux::rpm_erase_preview(&app.install_path).await?;
        let display = format!("rpm -e {}", target.nevra);
        (
            None,
            Some(display),
            Some(target.nevra.clone()),
            target.encode(),
        )
    } else if deb {
        let (label, proof) = super::deb::preview(state, &app, purge).await?;
        (Some(label.clone()), None, Some(label), proof)
    } else {
        (None, None, None, String::new())
    };
    #[cfg(not(target_os = "linux"))]
    let package_lock = package.clone();
    if package.is_none() && purge {
        return Err("此来源不支持清除包配置".into());
    }
    if single.is_none()
        && matches!(scope, InstallScope::ExternalInplace)
        && app.install_method.starts_with("portable_")
    {
        return Err("没有该文件的移除授权，请选择「从列表移除」".into());
    }

    let stamp = {
        let (package_lock, guard) = (package_lock.clone(), guard.clone());
        super::run_blocking(move || -> AppResult<_> {
            if let Some(label) = &package_lock {
                guard.lock_package(label)?;
            }
            Ok(guard.revision()?)
        })
        .await??
    };
    let proof = serde_json::to_string(&(&binding, stamp)).map_err(|e| e.to_string())?;
    let reviews = &state.install_locks().leftovers.reviews;
    let Some(token) = token else {
        let outcome = reviews.begin(
            state,
            &app,
            instance,
            super::review::PreviewSpec {
                purge,
                package,
                uninstaller,
                binding: proof,
            },
        )?;
        return Ok((outcome, app.install_method));
    };
    let mut operation = reviews.claim(state, &token, &app, &instance, purge, &proof)?;
    super::run_blocking(move || guard.invalidate()).await??;
    if let Err(error) = super::tools::detach_path(state, &app, &instance) {
        let _ = operation.finish(state, "cancelled", false).await;
        return Err(error);
    }
    let mut uncertain = None;
    // YeZi deleted the files itself; there is no installer residue to scan.
    let mut removed_files = false;
    let result: AppResult<bool> = async {
        if let Some(files) = single {
            operation.remove(state, files).await?;
            removed_files = true;
            return Ok(true);
        }
        match scope {
            InstallScope::NodePm => {
                super::node_pm::uninstall_managed(&app).await?;
                return Ok(true);
            }
            InstallScope::SelfManaged => {
                return Err(super::SELF_MANAGED_UNINSTALL.into());
            }
            InstallScope::YeziPortable => {
                let files = directory.ok_or("没有独占安装凭据，请手动移除或选择「从列表移除」")?;
                operation.remove(state, files).await?;
                removed_files = true;
            }
            InstallScope::MacosApp => {
                #[cfg(target_os = "macos")]
                {
                    operation.remove_bundle(state, &app).await?;
                    removed_files = true;
                }
                #[cfg(not(target_os = "macos"))]
                {
                    return Err(format!(
                        "非 macOS 环境无法自动移除 {}，请选择「从列表移除」",
                        app.app_name
                    )
                    .into());
                }
            }
            InstallScope::ExternalInplace | InstallScope::SystemInstaller => {
                #[cfg(target_os = "linux")]
                if rpm {
                    return match super::platform::linux::erase_rpm(&app.install_path, &binding)
                        .await?
                    {
                        Some(result) => Ok(result),
                        None => {
                            uncertain = Some("rpm 已报告完成，但软件包仍在数据库中；已保留安装记录，请在系统包管理器中核对。".into());
                            Ok(false)
                        }
                    };
                }
                #[cfg(target_os = "linux")]
                if deb {
                    return match super::deb::execute(state, &app, purge, &binding).await? {
                        Some(result) => Ok(result),
                        None => {
                            uncertain = Some("软件包可能已部分移除，尚未确认完成；已保留安装记录，请先在系统包管理器中核对，不要直接重试。".into());
                            Ok(false)
                        }
                    };
                }
                return Ok(run_official_uninstaller(&app, &binding, &mut uncertain).await?);
            }
        }
        Ok(true)
    }
    .await;
    if let Some(message) = uncertain {
        let _ = operation.finish(state, "needs_review", false).await;
        return Ok((Outcome::NeedsReview { message }, app.install_method));
    }
    match result {
        Ok(false) => {
            operation.finish(state, "cancelled", false).await?;
            return Ok((Outcome::Cancelled, app.install_method));
        }
        Err(err) => {
            let _ = operation.finish(state, "needs_review", false).await;
            return Err(err);
        }
        Ok(true) => {}
    }
    #[cfg(windows)]
    let link_result = if binding.is_empty() {
        Ok(())
    } else {
        cleanup_desktop_shortcuts(&binding).await
    };

    if let Err(error) = operation.finish(state, "removed", true).await {
        return Ok((
            Outcome::completed(Some(format!(
                "程序已移除，记录待核对：{error}；请先核对历史和原位置，不要重新卸载。"
            ))),
            app.install_method,
        ));
    }
    #[cfg(windows)]
    if let Err(e) = link_result {
        return Ok((
            Outcome::completed(Some(format!(
                "程序已移除，快捷方式待核对：{e}；请先核对历史和原位置，不要重新卸载。"
            ))),
            app.install_method,
        ));
    }
    let method = app.install_method.clone();
    if removed_files {
        return Ok((Outcome::done(), method));
    }
    #[cfg(windows)]
    let outcome = if state.windows_discovery() {
        super::leftovers::scan(state, app, operation.record, operation.receipt).await
    } else {
        Outcome::done()
    };
    #[cfg(not(windows))]
    let outcome = Outcome::done();
    Ok((outcome, method))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_uninstaller_exit_and_inventory_are_consistent() {
        let temp = yezi_net::test_support::private_tempdir();
        let dir = temp.path().join("test app");
        fs::create_dir(&dir).unwrap();
        let source = dir.join("fixture.rs");
        let helper = dir.join("fixture.exe");
        fs::write(
            &source,
            r#"
            fn main() {
                let arg = std::env::args().nth(1).unwrap();
                if arg != "child" {
                    let status = arg.parse::<i32>().unwrap();
                    if status == 7 { return; } // false success
                    if status != 0 { std::process::exit(status) }
                    std::process::Command::new(std::env::current_exe().unwrap())
                        .arg("child").spawn().unwrap();
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
                let file=std::env::current_exe().unwrap().with_file_name("YeZiFixture.exe");
                assert_eq!(std::fs::read(&file).unwrap(),b"disposable test program");
                std::fs::remove_file(file).unwrap();
            }
        "#,
        )
        .unwrap();
        assert!(std::process::Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&helper)
            .status()
            .unwrap()
            .success());
        let exe = dir.join("YeZiFixture.exe");
        fs::write(&exe, b"disposable test program").unwrap();
        let mut state = crate::installer::TestInstallerHost::new(
            yezi_db::Database::open(temp.path().join("fixture.db")).unwrap(),
        );
        state.uninstaller_source = |_, _, _, cmd| cmd.map(str::to_owned);
        state.data_dir = Some(temp.path().to_owned());
        let desktop = state.desktop_dir().unwrap();
        fs::create_dir(&desktop).unwrap();
        let (link, proof) =
            crate::installer::paths::create_desktop_shortcut(&desktop, "YeZiFixture", &exe)
                .unwrap();
        for code in [1223, 1602, 1603, 7, 0] {
            let mut app: InstalledApp = serde_json::from_value(serde_json::json!({
                "app_id":"test/fixture","app_name":"YeZiFixture","install_path":exe,
                "version":"1","installed_at":100,"install_method":"system_import",
                "asset_name":"","asset_sha256":"",
                "uninstall_command":format!("\"{}\" {code}",helper.display())
            }))
            .unwrap();
            app.install_scope = Some(InstallScope::ExternalInplace);
            {
                let db = state.db().unwrap();
                db.save_installed_app(&app).unwrap();
                let instance = db.installation(&app.app_id).unwrap();
                db.exec_write("INSERT OR IGNORE INTO desktop_shortcuts(installation_id,path,target,proof) VALUES(?1,?2,?3,?4)",
                    rusqlite::params![instance.installation_id,link.to_str().unwrap(),app.install_path,proof]).unwrap();
            }
            let result = crate::installer::InstallEngine::uninstall_reviewed(
                &state,
                &app.app_id,
                None,
                false,
            )
            .await;
            let Outcome::Confirm { token, .. } = result.unwrap() else {
                panic!("preview required")
            };
            assert!(exe.exists());
            let result = crate::installer::InstallEngine::uninstall_reviewed(
                &state,
                &app.app_id,
                Some(token),
                false,
            )
            .await;
            match (code, result.unwrap()) {
                (0, Outcome::Done { .. }) => (),
                // A cancelled wizard, or a clean exit that removed nothing,
                // keeps the record without a pending review.
                (7 | 1602 | 1223, Outcome::Cancelled) => (),
                (1603, Outcome::NeedsReview { message }) => {
                    assert!(message.contains("1603") && message.contains("从列表移除"))
                }
                (code, other) => panic!("unexpected uninstaller outcome for {code}: {other:?}"),
            }
            assert_eq!(exe.exists(), code != 0);
            assert_eq!(link.exists(), code != 0);
            let history: String = state.db().unwrap().conn().query_row(
                "SELECT status FROM lifecycle_operations WHERE kind='uninstall' ORDER BY rowid DESC LIMIT 1",
                [], |r| r.get(0)
            ).unwrap();
            assert_eq!(
                history,
                match code {
                    0 => "removed",
                    1603 => "needs_review",
                    _ => "cancelled",
                }
            );
            assert_eq!(
                state
                    .db()
                    .unwrap()
                    .get_managed_record(&app.app_id)
                    .unwrap()
                    .is_some(),
                code != 0
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn official_uninstaller_must_be_a_local_program_or_a_product_removal() {
        let temp = yezi_net::test_support::private_tempdir();
        let exe = temp.path().join("tool.exe");
        let unins = temp.path().join("unins000.exe");
        fs::write(&exe, b"program").unwrap();
        fs::write(&unins, b"uninstaller").unwrap();
        let app = |cmd: &str| -> InstalledApp {
            serde_json::from_value(serde_json::json!({
                "app_id":"test/tool","app_name":"Tool","install_path":exe,
                "version":"1","installed_at":1,"install_method":"system_import",
                "install_scope":"external_inplace","asset_name":"","asset_sha256":"",
                "uninstall_command":cmd
            }))
            .unwrap()
        };
        let recorded: super::super::UninstallerSource = |_, _, _, cmd| cmd.map(str::to_owned);
        let txt = temp.path().join("readme.txt");
        for bad in [
            "unins000.exe /S".to_string(),
            format!("\"{}\"", txt.display()),
            format!("\"{}\u{7}\" /S", unins.display()),
            format!("\"{} /S", unins.display()),
            "msiexec /x not-a-product".into(),
            "msiexec.exe /i {43267239-105f-4021-9006-273ac8272000}".into(),
        ] {
            assert!(
                identify_official(recorded, false, &app(&bad)).is_err(),
                "{bad}"
            );
        }
        let good = format!("\"{}\" /S", unins.display());
        let plan = identify_official(recorded, false, &app(&good)).unwrap();
        let msi = "MsiExec.exe /X{43267239-105f-4021-9006-273ac8272000}";
        identify_official(recorded, false, &app(msi)).unwrap();
        // A program that already updated itself or vanished can still be
        // handed to its own uninstaller without re-hashing the main binary.
        fs::write(&exe, b"self-updated program").unwrap();
        let updated = identify_official(recorded, false, &app(&good)).unwrap();
        assert!(updated == plan);
        fs::remove_file(&exe).unwrap();
        let gone = identify_official(recorded, false, &app(&good)).unwrap();
        assert!(gone == plan);

        // Contradictory live MSI registration must never fall back to a cached command,
        // while a missing live registration still falls back to cached.
        let cached_msi = "MsiExec.exe /X{43267239-105f-4021-9006-273ac8272000}";
        let err = resolve_official_registration(
            Some(Err(super::super::paths::RegistrationError::Contradictory(
                "官方卸载命令指向的 MSI 产品与注册项不一致".into(),
            ))),
            recorded,
            &app(cached_msi),
            Some(cached_msi),
        );
        assert!(err.is_err());
        let (_, fallback_cmd) = resolve_official_registration(
            Some(Err(super::super::paths::RegistrationError::NotFound(
                "未找到".into(),
            ))),
            recorded,
            &app(cached_msi),
            Some(cached_msi),
        )
        .unwrap();
        assert_eq!(fallback_cmd, cached_msi);
    }

    #[test]
    fn external_inplace_never_deletes_external_files_even_with_portable_method() {
        let temp = tempfile::tempdir().unwrap();
        let bin_dir = temp.path().join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let exe = bin_dir.join("jbgit.exe");
        let sibling = bin_dir.join("rg.exe");
        fs::write(&exe, b"jbgit").unwrap();
        fs::write(&sibling, b"rg").unwrap();

        let db = yezi_db::Database::open_in_memory().unwrap();
        db.save_installed_app(&InstalledApp {
            app_id: "owner/jbgit".to_string(),
            app_name: "jbgit".to_string(),
            version: "2.0.0".to_string(),
            version_source: yezi_model::models::VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "portable_binary".to_string(),
            install_scope: Some(InstallScope::ExternalInplace),
            install_path: exe.to_string_lossy().to_string(),
            asset_name: "jbgit-windows-amd64.exe".to_string(),
            asset_sha256: "sha".to_string(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        })
        .unwrap();

        let state = crate::installer::TestInstallerHost::new(db);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let err = rt
            .block_on(crate::installer::InstallEngine::uninstall_reviewed(
                &state,
                "owner/jbgit",
                None,
                false,
            ))
            .unwrap_err()
            .to_string();
        assert!(err.contains("从列表移除"), "err: {err}");
        assert!(exe.exists(), "external binary must never be deleted");
        assert!(sibling.exists(), "sibling binary must remain intact");
    }

    #[test]
    fn uninstall_shared_dir_survives() {
        let base = tempfile::tempdir().unwrap();
        let shared = base.path().join("shared");
        let owned = base.path().join("owned").join("owner-repo");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&owned).unwrap();
        let exe = shared.join("app.exe");
        let precious = shared.join("precious.txt");
        fs::write(&exe, b"fake-exe").unwrap();
        fs::write(&precious, b"user data must survive").unwrap();

        cleanup_portable_path_in(&exe, &[owned]).unwrap();
        assert!(precious.exists());
        assert!(shared.exists());
    }

    #[test]
    fn uninstall_owned_dir_is_cleaned() {
        let base = tempfile::tempdir().unwrap();
        let owned = base.path().join("owned").join("owner-repo");
        fs::create_dir_all(&owned).unwrap();
        let exe = owned.join("app.exe");
        fs::write(&exe, b"fake-exe").unwrap();

        cleanup_portable_path_in(&exe, std::slice::from_ref(&owned)).unwrap();
        assert!(!owned.exists());
    }

    #[test]
    fn uninstall_custom_portable_dir_cleans_nested_owned_dir_without_touching_siblings() {
        let base = tempfile::tempdir().unwrap();
        let custom_base = base.path().join("custom-portable");
        let owned_dirs =
            resolve_owned_portable_dirs("owner/mytool", Some(custom_base.to_str().unwrap()));
        let custom_app_dir = custom_base.join("owner-mytool");
        let nested_bin = custom_app_dir.join("bin");
        let other_app_dir = custom_base.join("owner-other");
        fs::create_dir_all(&nested_bin).unwrap();
        fs::create_dir_all(&other_app_dir).unwrap();

        let exe = nested_bin.join("mytool.exe");
        let sibling_dll = custom_app_dir.join("lib.dll");
        let other_file = other_app_dir.join("keep.txt");
        fs::write(&exe, b"exe").unwrap();
        fs::write(&sibling_dll, b"dll").unwrap();
        fs::write(&other_file, b"keep").unwrap();

        cleanup_portable_path_in(&exe, &owned_dirs).unwrap();
        assert!(!custom_app_dir.exists());
        assert!(other_file.exists());
    }

    #[test]
    fn portable_method_covers_zip_tarball_and_binary() {
        let is_portable = |method: &str| {
            crate::installer::AssetKind::from_str_opt(method).is_some_and(|k| k.is_portable())
        };
        assert!(is_portable("portable_zip"));
        assert!(is_portable("portable_tarball"));
        assert!(is_portable("Portable_Binary"));
        assert!(!is_portable("msi"));
        assert!(!is_portable("setup_exe"));
        assert!(!is_portable("system_import"));
    }

    #[test]
    fn quoted_and_unquoted_uninstaller_commands_parse_safely() {
        let (exe, args) = parse_uninstaller_command(r#""C:\Program Files\App\unins.exe" /S /x=1"#);
        assert_eq!(exe, r"C:\Program Files\App\unins.exe");
        assert_eq!(args, vec!["/S", "/x=1"]);

        let (exe2, args2) =
            parse_uninstaller_command(r#"MsiExec.exe /X{ABC-123} /L*v "C:\My Logs\msi.log""#);
        assert_eq!(exe2, "MsiExec.exe");
        assert_eq!(args2, vec!["/X{ABC-123}", "/L*v", r"C:\My Logs\msi.log"]);
    }

    #[cfg(all(test, target_os = "windows"))]
    #[test]
    fn desktop_shortcut_cleanup_and_traversal_guards() {
        let base = yezi_net::test_support::private_tempdir();
        let desktop = base.path().join("Desktop");
        fs::create_dir(&desktop).unwrap();
        let exe = base.path().join("fixture.exe");
        fs::write(&exe, b"temporary application").unwrap();
        let (path, proof) =
            crate::installer::paths::create_desktop_shortcut(&desktop, "Fixture", &exe).unwrap();
        let receipt =
            verified_link(path.clone(), exe.to_str().unwrap(), proof.clone(), &desktop).unwrap();
        assert!(verified_link(
            path.clone(),
            exe.to_str().unwrap(),
            proof.clone(),
            base.path()
        )
        .is_none());
        assert!(
            crate::installer::paths::create_desktop_shortcut(&desktop, "Fixture", &exe).is_none()
        );
        let original = desktop.join("original.lnk");
        fs::rename(&path, &original).unwrap();
        fs::copy(&original, &path).unwrap();
        assert!(verified_link(path.clone(), exe.to_str().unwrap(), proof, &desktop).is_none());
        fs::remove_file(&exe).unwrap();
        let dest = base.path().join("backup.lnk");
        assert!(crate::installer::protected::relocate(&path, &dest, &receipt.proof).is_err());
        assert!(path.exists());
        crate::installer::protected::relocate(&original, &dest, &receipt.proof).unwrap();
        assert!(dest.exists() && path.exists());
    }

    #[cfg(all(test, target_os = "windows"))]
    #[test]
    fn owned_process_handle_closes_kernel_handle_on_final_drop() {
        use crate::installer::platform::windows::OwnedProcessHandle;
        use std::sync::Arc;
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_INVALID_HANDLE};
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcessId, GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };

        let raw =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, GetCurrentProcessId()) };
        assert!(!raw.is_null());
        let holder = Arc::new(OwnedProcessHandle(raw));
        let worker_clone = Arc::clone(&holder);
        let mut code: u32 = 0;
        drop(holder);
        assert_ne!(
            unsafe { GetExitCodeProcess(worker_clone.raw(), &mut code) },
            0
        );
        drop(worker_clone);
        assert_eq!(unsafe { GetExitCodeProcess(raw, &mut code) }, 0);
        assert_eq!(unsafe { GetLastError() }, ERROR_INVALID_HANDLE);
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use crate::installer::{InstallEngine, TestInstallerHost};

    #[tokio::test]
    async fn preview_cannot_delete_and_reinstall_invalidates_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let db = yezi_db::Database::open(dir.path().join("db")).unwrap();
        let path = dir.path().join("test-cli/tool.exe");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"owned").unwrap();
        db.set_setting("portable_dir", dir.path().to_str().unwrap())
            .unwrap();
        let app: InstalledApp = serde_json::from_value(serde_json::json!({
            "app_id":"test/cli","app_name":"fixture","install_path":path,
            "version":"1","installed_at":100,"install_method":"portable_zip",
            "install_scope":"yezi_portable","asset_name":"","asset_sha256":""
        }))
        .unwrap();
        super::super::managed::record_installed(&db, &app).unwrap();
        let state = TestInstallerHost::new(db);
        let preview = InstallEngine::uninstall_reviewed(&state, &app.app_id, None, false)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"owned");
        let preview = serde_json::to_value(preview).unwrap();
        assert_eq!(preview["kind"], "confirm");
        let token = preview["token"].as_str().unwrap().to_string();
        super::super::managed::record_installed(&state.db().unwrap(), &app).unwrap();
        assert!(
            InstallEngine::uninstall_reviewed(&state, &app.app_id, Some(token), false)
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"owned");
    }
}
