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
    // The directory itself must not be a link or junction; its ancestors may
    // be (relocated profiles, mounted folders).
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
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
    main_proof: String,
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
fn identify_official(
    resolve: super::UninstallerSource,
    native: bool,
    app: &InstalledApp,
) -> Result<Official, String> {
    if super::appx_receipt::is_installed(app) {
        return Err("请在 Windows 设置中卸载此应用包。YeZi 不会直接删除包文件；重新盘点时会核对当前用户的注册状态".into());
    }
    let registration = native
        .then(|| super::paths::Registration::current(app))
        .transpose()?;
    let cmd = match &registration {
        Some(row) => row.command().to_owned(),
        None => resolve(
            &app.app_name,
            &app.app_id,
            &app.install_path,
            app.uninstall_command.as_deref(),
        )
        .ok_or("未找到唯一匹配的官方卸载程序，请手动卸载或选择「从列表移除」")?,
    };
    if cmd.chars().any(char::is_control)
        || !cmd.matches('"').count().is_multiple_of(2)
        || app
            .uninstall_command
            .as_deref()
            .map(str::trim)
            .is_some_and(|cached| !cached.is_empty() && cached != cmd.trim())
    {
        return Err("官方卸载命令与原记录不一致".into());
    }
    let uninstaller_cmd = cmd.as_str();
    let (mut executable, arguments) = parse_uninstaller_command(uninstaller_cmd);
    if matches!(
        executable.to_ascii_lowercase().as_str(),
        "msiexec" | "msiexec.exe"
    ) {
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
    let main_proof = super::single_file::proof(Path::new(&app.install_path))?;
    let exe_proof =
        super::leftovers::file_proof(Path::new(&executable)).map_err(|e| e.to_string())?;
    Ok(Official {
        registration,
        executable,
        arguments,
        exe_proof,
        main_proof,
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
) -> AppResult<String> {
    use rusqlite::OptionalExtension;
    let guard = super::coordination::current_guard().ok_or("缺少卸载锁")?;
    let official = if instance.layout != "single_file"
        && matches!(
            scope,
            InstallScope::SystemInstaller | InstallScope::ExternalInplace
        ) {
        let resolve = state.uninstaller_source();
        let row = app.clone();
        let native = state.windows_discovery();
        let proof = if native {
            Some(
                instance
                    .file_proof
                    .clone()
                    .filter(|_| instance.layout == "official")
                    .ok_or("缺少来自原始安装的卸载身份，请手动卸载或选择「从列表移除」")?,
            )
        } else {
            None
        };
        let plan = super::run_blocking(move || -> Result<Official, String> {
            let plan = identify_official(resolve, native, &row)?;
            if let Some(expected) = proof {
                if official_binding_digest(&plan)? != expected {
                    return Err(
                        "原始安装或官方卸载程序已变化，请手动卸载或选择「从列表移除」".into(),
                    );
                }
            }
            Ok(plan)
        })
        .await??;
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
    serde_json::to_string(&WindowsBinding { official, link }).map_err(Into::into)
}

#[cfg(windows)]
async fn cleanup_desktop_shortcuts(
    state: &dyn InstallerHost,
    binding: &str,
    operation: &str,
) -> AppResult<()> {
    if binding.is_empty() {
        return Ok(());
    }
    let Some(link) = serde_json::from_str::<WindowsBinding>(binding)?.link else {
        return Ok(());
    };
    let data = state.installer_data_dir().ok_or("无恢复目录")?;
    let folder = format!("shortcut-{operation}");
    let directory =
        super::run_blocking(move || super::protected::private_root(&data, &folder)).await??;
    let dest = directory.join("shortcut.lnk");
    let snapshot = serde_json::to_string(&(&link, &dest))?;
    let id = super::review::random_id()?;
    {
        let db = state.db()?;
        db.durable(||{
            if db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status)
                SELECT ?1,app_id,installation_id,generation,'shortcut',?2,'pending' FROM lifecycle_operations
                WHERE id=?3 AND kind='uninstall' AND status='pending'",rusqlite::params![id,snapshot,operation])?!=1 {
                return Err(rusqlite::Error::QueryReturnedNoRows)
            }
            Ok(())
        })?;
    }
    // Resolve the target before uninstall; afterward only the exact original
    // link (including its bytes and file identity) can be moved.
    let result =
        super::run_blocking(move || super::protected::relocate(&link.path, &dest, &link.proof))
            .await?;
    let status = if result.is_ok() {
        "removed"
    } else {
        "needs_review"
    };
    let db = state.db()?;
    db.durable(|| {
        db.exec_write(
            "UPDATE lifecycle_operations SET status=?1 WHERE id=?2",
            [status, &id],
        )
    })?;
    result
}

#[cfg(windows)]
fn execute_uninstallation_inner(
    resolve: super::UninstallerSource,
    row: InstalledApp,
    plan: Official,
    started: &mut bool,
) -> Result<bool, String> {
    if identify_official(resolve, plan.registration.is_some(), &row)? != plan {
        return Err("卸载程序或安装对象已变化".into());
    }
    let main = Path::new(&row.install_path);
    let mut pins =
        super::leftovers::pin_program(main, &plan.main_proof).map_err(|e| e.to_string())?;
    pins.extend(
        super::leftovers::pin_program(Path::new(&plan.executable), &plan.exe_proof)
            .map_err(|e| e.to_string())?,
    );
    let success = super::platform::windows::uninstall(
        &plan.executable,
        &plan.arguments,
        main,
        pins,
        started,
    )?;
    if success {
        if let Some(registration) = plan.registration {
            registration.confirm_absent()?;
        }
    }
    Ok(success)
}

#[cfg(any(windows, test))]
fn official_completion(
    started_or_unknown: bool,
    result: Result<bool, String>,
    review: &mut Option<String>,
) -> Result<bool, String> {
    match result {
        Err(e) if started_or_unknown => {
            *review = Some(format!("卸载可能已部分执行，已保留安装记录；请等待进程结束并在系统中核对，不要直接重试。{e}"));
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
    for code in [1602, 1223] {
        for present in [true, false] {
            let mut review = None;
            let status = uninstall_result(Ok(code), true, present);
            assert!(!official_completion(true, status, &mut review).unwrap());
            assert!(review.unwrap().contains(&code.to_string()));
        }
    }
    for msg in ["超时", "1603", "主程序仍存在", "注册项未移除"] {
        let mut review = None;
        assert!(!official_completion(true, Err(msg.into()), &mut review).unwrap());
        assert!(review.unwrap().contains(msg));
    }
}

async fn run_official_uninstaller(
    state: &dyn InstallerHost,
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
        let resolve = state.uninstaller_source();
        let row = app.clone();
        // A timed-out waiter cannot release the install lock. run_blocking
        // retains the guard until this exact job and its children have exited.
        let task = super::run_blocking(move || {
            let mut started = false;
            let result = execute_uninstallation_inner(resolve, row, plan, &mut started);
            (started, result)
        });
        let (started_or_unknown, result) =
            match tokio::time::timeout(std::time::Duration::from_secs(600), task).await {
                Err(_) => (true, Err("等待卸载超时".into())),
                Ok(Err(e)) => (true, Err(e.to_string())),
                Ok(Ok(pair)) => pair,
            };
        let result = match result {
            Ok(true) => {
                let app = app.clone();
                super::run_blocking(move || {
                    if super::managed::installed_path_present(&app).map_err(|e| e.to_string())? {
                        return Err("应用主程序仍存在".into());
                    }
                    Ok(true)
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result)
            }
            other => other,
        };
        official_completion(started_or_unknown, result, review)
    }
    #[cfg(not(windows))]
    {
        let _ = (state, app, binding, review);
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
            return Err("请在 Windows 设置中卸载此应用包。YeZi 不会直接删除包文件；重新盘点时会核对当前用户的注册状态".into());
        }
        let instance = db.installation(app_id)?;
        super::tools::require_path_detached(&db, &instance)?;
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
                let files = super::protected::Files::current(&app, instance.file_proof.as_deref())?;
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
                    || instance.file_proof.as_ref() != Some(&super::bundle::prove(&app)?))
            {
                return Err("应用包缺少原安装凭据或已变化，请手动核对".into());
            }
            Ok((single, directory))
        })
        .await??
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let (package, binding): (Option<String>, String) = (None, String::new());
    #[cfg(windows)]
    let (package, binding): (Option<String>, String) = (
        None,
        if single.is_some() || scope == InstallScope::NodePm {
            String::new()
        } else {
            windows_binding(state, &app, &instance, scope).await?
        },
    );
    #[cfg(target_os = "linux")]
    if matches!(
        scope,
        InstallScope::ExternalInplace | InstallScope::SystemInstaller
    ) {
        let imported = app.install_method.eq_ignore_ascii_case("system_import");
        let owner = if imported {
            let probe = state.package_probe();
            let path = app.install_path.clone();
            super::run_blocking(move || probe(&path)).await?
        } else {
            None
        };
        if app.install_method.eq_ignore_ascii_case("rpm")
            || matches!(owner, Some(Some(super::AssetKind::Rpm)))
        {
            // No native distribution policy has verified an erase. Never issue a
            // deb confirmation, or present the unrelated generic removal form.
            return Err("此程序由 RPM 管理，YeZi 尚无法核实发行版的卸载保护策略。请使用系统软件包管理器，或仅从列表移除。".into());
        }
        if owner == Some(None) {
            return Err("系统包管理器归属不明确，请在原系统软件包管理器中核对。".into());
        }
    }
    #[cfg(target_os = "linux")]
    let deb = single.is_none()
        && matches!(
            scope,
            InstallScope::ExternalInplace | InstallScope::SystemInstaller
        )
        && (app.install_method.eq_ignore_ascii_case("deb")
            || app.install_method.eq_ignore_ascii_case("system_import"));
    #[cfg(target_os = "linux")]
    let (package, binding) = if deb {
        let (label, proof) = super::deb::preview(state, &app, purge).await?;
        (Some(label), proof)
    } else {
        (None, String::new())
    };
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
        let (package, guard) = (package.clone(), guard.clone());
        super::run_blocking(move || -> AppResult<_> {
            if let Some(label) = &package {
                guard.lock_package(label)?;
            }
            Ok(guard.revision()?)
        })
        .await??
    };
    let proof = serde_json::to_string(&(&binding, stamp)).map_err(|e| e.to_string())?;
    let reviews = &state.install_locks().leftovers.reviews;
    let Some(token) = token else {
        let outcome = reviews.begin(state, &app, instance, purge, package, proof)?;
        return Ok((outcome, app.install_method));
    };
    let mut operation = reviews.claim(state, &token, &app, &instance, purge, &proof)?;
    super::run_blocking(move || guard.invalidate()).await??;
    let mut uncertain = None;
    let result: AppResult<bool> = async {
        if let Some(files) = single {
            operation.isolate(state, files).await?;
            return Ok(true);
        }
        match scope {
            InstallScope::NodePm => {
                super::node_pm::uninstall_managed(&app).await?;
                return Ok(true);
            }
            InstallScope::YeziPortable => {
                let files = directory.ok_or("没有独占安装凭据，请手动移除或选择「从列表移除」")?;
                operation.isolate(state, files).await?;
            }
            InstallScope::MacosApp => {
                #[cfg(target_os = "macos")]
                {
                    operation.isolate_bundle(state, &app).await?;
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
                if deb {
                    return match super::deb::execute(state, &app, purge, &binding).await? {
                        Some(result) => Ok(result),
                        None => {
                            uncertain = Some("软件包可能已部分移除，尚未确认完成；已保留安装记录，请先在系统包管理器中核对，不要直接重试。".into());
                            Ok(false)
                        }
                    };
                }
                return Ok(run_official_uninstaller(state, &app, &binding, &mut uncertain).await?);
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
        cleanup_desktop_shortcuts(state, &binding, &operation.record.id).await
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
    if operation.record.backup.is_some() {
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
                (7, Outcome::NeedsReview { message }) => assert!(message.contains("仍存在")),
                (1602 | 1223 | 1603, Outcome::NeedsReview { message }) => {
                    assert!(message.contains(&code.to_string()))
                }
                _ => panic!("unexpected uninstaller outcome for {code}"),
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
                    _ => "needs_review",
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
