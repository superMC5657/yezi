use super::leftovers::Outcome;
use super::paths::{is_owned_portable_dir, resolve_owned_portable_dirs};
use super::plan;
#[cfg(target_os = "windows")]
use super::platform::windows::shell_execute_open_wait;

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

#[cfg(target_os = "windows")]
fn is_nsis_uninstaller(exe_str: &str) -> bool {
    let path = std::path::Path::new(exe_str);
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if name.starts_with("unins000") || name.starts_with("unins001") {
        return false;
    }
    if name.starts_with("uninstall") || name == "uninst.exe" || name.starts_with("unins_") {
        return true;
    }

    if let Ok(mut file) = std::fs::File::open(path) {
        use std::io::Read;
        let mut buf = [0u8; 262144];
        if let Ok(n) = file.read(&mut buf) {
            if buf[..n].windows(12).any(|w| w == b"NullsoftInst") {
                return true;
            }
        }
    }

    false
}

#[cfg(target_os = "windows")]
fn is_file_locked(path: &std::path::Path) -> bool {
    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
    {
        Ok(_) => false,
        Err(e) => e.raw_os_error() == Some(32) || e.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

#[cfg(target_os = "windows")]
fn find_running_nsis_temp_exe() -> Option<std::path::PathBuf> {
    let temp_dir = std::env::temp_dir();
    if let Ok(entries) = std::fs::read_dir(&temp_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if name.starts_with("~nsu") {
                    if let Ok(sub_entries) = std::fs::read_dir(&p) {
                        for sub in sub_entries.flatten() {
                            let sub_p = sub.path();
                            if sub_p.is_file() {
                                if let Some(ext) = sub_p.extension() {
                                    if ext.eq_ignore_ascii_case("exe") && is_file_locked(&sub_p) {
                                        return Some(sub_p);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn validate_lnk_for_launch(exe: &str) -> Result<(), String> {
    const FORBIDDEN: &[char] = &['"', '&', '|', '^', '<', '>', '%', '!', '\n', '\r'];
    if !exe.to_lowercase().ends_with(".lnk") {
        return Err(format!("卸载目标不是 .lnk 快捷方式: {}", exe));
    }
    if !std::path::Path::new(exe).is_file() {
        return Err(format!("卸载快捷方式不存在或不可访问: {}", exe));
    }
    if let Some(c) = exe.chars().find(|c| FORBIDDEN.contains(c)) {
        return Err(format!(
            "卸载快捷方式路径含 shell 元字符 {:?}，已拒绝执行；请在系统设置中手动卸载该应用",
            c
        ));
    }
    Ok(())
}

/// 执行官方卸载向导并等待用户操作完成，随后核验卸载状态。
pub async fn execute_uninstallation(
    uninstaller_cmd: &str,
    main_install_path: &str,
    app_name: &str,
) -> Result<(), String> {
    execute_uninstallation_inner(uninstaller_cmd, main_install_path, app_name)
        .await
        .and_then(|done| {
            if done {
                Ok(())
            } else {
                Err("用户取消卸载".into())
            }
        })
}

async fn execute_uninstallation_inner(
    uninstaller_cmd: &str,
    main_install_path: &str,
    app_name: &str,
) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        use std::time::Duration;

        let (exe, args) = parse_uninstaller_command(uninstaller_cmd);
        let is_lnk = exe.to_lowercase().ends_with(".lnk");

        let status = if is_lnk {
            validate_lnk_for_launch(&exe)?;
            shell_execute_open_wait(&exe, "卸载快捷方式").await?
        } else {
            let is_nsis = is_nsis_uninstaller(&exe);
            let mut std_cmd = std::process::Command::new(&exe);
            std_cmd.args(&args);

            let mut cmd = tokio::process::Command::from(std_cmd);
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("无法调起 {} 的官方卸载程序 ({}): {}", app_name, exe, e))?;
            let exit_status = child
                .wait()
                .await
                .map_err(|e| format!("卸载向导运行异常: {}", e))?;

            if is_nsis {
                let mut temp_uninstaller = None;
                for _ in 0..20 {
                    if let Some(temp_exe) = find_running_nsis_temp_exe() {
                        temp_uninstaller = Some(temp_exe);
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }

                if let Some(temp_exe) = temp_uninstaller {
                    const NSIS_LOCK_WAIT_TIMEOUT_MS: u64 = 60_000;
                    let mut waited_ms: u64 = 0;
                    while is_file_locked(&temp_exe) && temp_exe.exists() {
                        if waited_ms >= NSIS_LOCK_WAIT_TIMEOUT_MS {
                            return Err(format!(
                                "NSIS 临时卸载器仍被占用（已等待 {} 秒）: {}。请关闭相关进程或完成系统卸载向导后重试",
                                NSIS_LOCK_WAIT_TIMEOUT_MS / 1000,
                                temp_exe.display()
                            ));
                        }
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        waited_ms += 500;
                    }
                }
            }

            exit_status
        };

        if matches!(status.code(), Some(1602 | 1223)) {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(800)).await;

        let exe_path = std::path::Path::new(main_install_path.trim_matches('"'));
        let has_target_path = !main_install_path.is_empty();
        let still_present = || {
            super::managed::program_present(exe_path, app_name, app_name)
                .map_err(|e| format!("无法核实卸载结果: {e}"))
        };

        if has_target_path && still_present()? {
            let mut still_exists = true;
            for _ in 0..3 {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if !still_present()? {
                    still_exists = false;
                    break;
                }
            }

            if still_exists {
                let code = status.code().unwrap_or(-1);
                return Err(format!(
                    "应用主程序仍完好存在（退出代码: {}），卸载向导已被用户取消或尚未完成",
                    code
                ));
            }
        }
        if !status.success() {
            let code = status.code().unwrap_or(-1);
            return Err(format!("卸载向导异常退出 (退出代码: {})", code));
        }

        Ok(true)
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (main_install_path, app_name);
        let (exe, args) = parse_uninstaller_command(uninstaller_cmd);
        if exe.trim().is_empty() {
            return Err("卸载命令为空，已拒绝执行".to_string());
        }
        let mut child = tokio::process::Command::new(&exe)
            .args(&args)
            .spawn()
            .map_err(|e| format!("执行卸载脚本失败: {}", e))?;
        let status = child
            .wait()
            .await
            .map_err(|e| format!("卸载进程异常: {}", e))?;
        if status.success() {
            Ok(true)
        } else {
            Err(format!("卸载未能成功完成 (退出代码: {:?})", status.code()))
        }
    }
}

pub(crate) fn is_safe_owned_dir_for_removal(owned_dir: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(owned_dir) else {
        return false;
    };
    #[cfg(windows)]
    if owned_dir.ancestors().any(|p| {
        std::fs::symlink_metadata(p).map_or(true, |m| {
            std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x400 != 0
        })
    }) {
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

#[cfg(target_os = "windows")]
fn deletable_desktop_lnk(desktop: &std::path::Path, app_name: &str) -> Option<std::path::PathBuf> {
    if app_name.trim().is_empty() {
        return None;
    }
    let name = super::sanitize_shortcut_name(app_name);
    let lnk = desktop.join(format!("{}.lnk", name));
    if !lnk.is_file() {
        return None;
    }
    let canon_lnk = lnk.canonicalize().ok()?;
    let canon_desktop = desktop.canonicalize().ok()?;
    (canon_lnk.starts_with(&canon_desktop) && canon_lnk.parent() == Some(canon_desktop.as_path()))
        .then_some(lnk)
}

#[cfg(target_os = "windows")]
fn cleanup_desktop_shortcuts_in(
    desktop: &std::path::Path,
    app_name: &str,
    app_id: &str,
    owns: impl Fn(&std::path::Path) -> bool,
) {
    let mut seen: Vec<String> = Vec::new();
    for raw in [app_name, app_id] {
        if raw.trim().is_empty() {
            continue;
        }
        let key = super::sanitize_shortcut_name(raw).to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        if let Some(lnk) = deletable_desktop_lnk(desktop, raw).filter(|p| owns(p)) {
            if let Err(e) = std::fs::remove_file(&lnk) {
                let mut ev =
                    yezi_net::z_log::WideEvent::new("installer", "shortcut cleanup failed");
                ev.field(
                    "reason",
                    yezi_net::log_support::short_reason(&e.to_string()),
                )
                .dev(
                    "file",
                    yezi_net::log_support::file_base(&lnk.to_string_lossy()),
                );
                ev.warn();
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn cleanup_desktop_shortcuts(app_name: &str, app_id: &str, path: &str) {
    let desktop = super::paths::user_desktop_dir();
    cleanup_desktop_shortcuts_in(&desktop, app_name, app_id, |p| {
        yezi_scanner::AppScanner::resolve_lnk_target(p)
            .is_some_and(|target| target == std::path::Path::new(path.trim_matches('"')))
    });
}

async fn run_official_uninstaller(
    state: &dyn InstallerHost,
    app: &InstalledApp,
) -> Result<bool, String> {
    let resolve_uninstaller_command = state.uninstaller_source();
    let resolved_uninst = {
        let (name, id, path, cmd) = (
            app.app_name.clone(),
            app.app_id.clone(),
            app.install_path.clone(),
            app.uninstall_command.clone(),
        );
        super::run_blocking(move || resolve_uninstaller_command(&name, &id, &path, cmd.as_deref()))
            .await
            .map_err(|e| e.to_string())?
    };

    if let Some(cmd_str) = resolved_uninst {
        if !execute_uninstallation_inner(&cmd_str, &app.install_path, &app.app_name).await? {
            return Ok(false);
        }
        let record = app.clone();
        let present = super::run_blocking(move || super::managed::installed_path_present(&record))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("无法核实卸载结果: {e}"))?;
        if present {
            return Err("应用主程序仍存在，卸载尚未完成或已取消".into());
        }
        Ok(true)
    } else {
        Err(format!(
            "未在系统中检测到 {} 的官方卸载程序。如需从 YeZi 中移除管理记录，请在卡片更多操作中选择「从列表移除」",
            app.app_name
        ))
    }
}

#[cfg(target_os = "macos")]
fn cleanup_yezi_macos_app_bundle(install_path: &str, app_name: &str) -> Result<(), String> {
    let p = Path::new(install_path.trim().trim_matches('"'));
    let is_real_app = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        && std::fs::symlink_metadata(p)
            .map(|m| m.file_type().is_dir())
            .unwrap_or(false);
    if !is_real_app {
        return Err(format!(
            "未找到可安全移除的 {} 应用包。如需仅移除列表记录，请选择「从列表移除」",
            app_name
        ));
    }
    let mut allowed_roots = vec![std::path::PathBuf::from("/Applications")];
    if let Some(home) = super::paths::user_home_dir() {
        allowed_roots.push(home.join("Applications"));
    }
    let in_allowed_apps = p.parent().is_some_and(|parent| {
        allowed_roots
            .iter()
            .any(|root| root.exists() && is_owned_portable_dir(parent, root))
    });
    if !in_allowed_apps || plan::detect_external_pm(p, None).is_some() {
        return Err(format!(
            "应用包 {} 不在 YeZi 可控的应用目录内，请手动删除后使用「从列表移除」",
            p.display()
        ));
    }
    std::fs::remove_dir_all(p)
        .map_err(|e| format!("移除 macOS 应用包失败 ({}): {}", p.display(), e))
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
        (
            app,
            db.installation(app_id)?,
            db.get_setting("portable_dir")?,
        )
    };
    let owned_portable_dirs =
        resolve_owned_portable_dirs(&app.app_id, custom_portable_dir.as_deref());
    let scope = app
        .install_scope
        .unwrap_or_else(|| plan::infer_legacy_scope(&app, &owned_portable_dirs));

    #[cfg(not(target_os = "linux"))]
    let (package, binding): (Option<String>, String) = (None, String::new());
    #[cfg(target_os = "linux")]
    let deb = matches!(
        scope,
        InstallScope::ExternalInplace | InstallScope::SystemInstaller
    ) && (app.install_method.eq_ignore_ascii_case("deb")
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
    if matches!(scope, InstallScope::ExternalInplace) && app.install_method.starts_with("portable_")
    {
        return Err("没有该文件的移除授权，请选择「从列表移除」".into());
    }
    let guard = super::coordination::current_guard().ok_or("缺少安装操作锁")?;
    guard.lock_installed(&app)?;
    if let Some(label) = &package {
        guard.lock_package(label)?;
    }
    let proof = serde_json::to_string(&(&binding, guard.revision()?)).map_err(|e| e.to_string())?;
    let reviews = &state.install_locks().leftovers.reviews;
    let Some(token) = token else {
        let outcome = reviews.begin(state, &app, instance, purge, package, proof)?;
        return Ok((outcome, app.install_method));
    };
    let mut operation = reviews.claim(state, &token, &app, &instance, purge, &proof)?;
    guard.invalidate()?;
    let result: AppResult<bool> = async {
        match scope {
            InstallScope::NodePm => {
                super::node_pm::uninstall_managed(&app).await?;
                return Ok(true);
            }
            InstallScope::YeziPortable => {
                let path = std::path::PathBuf::from(&app.install_path);
                let owned = owned_portable_dirs.clone();
                super::run_blocking(move || {
                    cleanup_portable_path_in(&path, &owned)?;
                    if path.try_exists().unwrap_or(true) {
                        return Err("无法确认便携程序已移除，请核对安装路径".to_string());
                    }
                    Ok::<_, String>(())
                })
                .await??;
            }
            InstallScope::MacosApp => {
                #[cfg(target_os = "macos")]
                {
                    let install_path = app.install_path.clone();
                    let app_name = app.app_name.clone();
                    super::run_blocking(move || {
                        cleanup_yezi_macos_app_bundle(&install_path, &app_name)
                    })
                    .await??;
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
                    return super::deb::execute(state, &app, purge, &binding).await;
                }
                return Ok(run_official_uninstaller(state, &app).await?);
            }
        }
        Ok(true)
    }
    .await;
    match result {
        Ok(false) => {
            operation.finish(state, "cancelled", false)?;
            return Ok((Outcome::Cancelled, app.install_method));
        }
        Err(err) => {
            let _ = operation.finish(state, "needs_review", false);
            return Err(err);
        }
        Ok(true) => {}
    }
    #[cfg(target_os = "windows")]
    if matches!(
        scope,
        InstallScope::YeziPortable | InstallScope::SystemInstaller
    ) {
        cleanup_desktop_shortcuts(&app.app_name, &app.app_id, &app.install_path);
    }

    if let Err(error) = operation.finish(state, "removed", true) {
        return Err(format!("程序已移除，记录待核对：{error}").into());
    }
    let method = app.install_method.clone();
    #[cfg(windows)]
    let outcome = super::leftovers::scan(state, app, operation.record, operation.receipt).await;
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
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("test app");
        fs::create_dir(&dir).unwrap();
        let source = dir.join("fixture.rs");
        let helper = dir.join("fixture.exe");
        fs::write(
            &source,
            r#"
            fn main() {
                let status = std::env::args().nth(1).unwrap().parse::<i32>().unwrap();
                if status != 0 { std::process::exit(status) }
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
        let mut state =
            crate::installer::TestInstallerHost::new(yezi_db::Database::open_in_memory().unwrap());
        state.uninstaller_source = |_, _, _, cmd| cmd.map(str::to_owned);
        for code in [1602, 1603, 0] {
            let mut app: InstalledApp = serde_json::from_value(serde_json::json!({
                "app_id":"test/fixture","app_name":"YeZiFixture","install_path":exe,
                "version":"1","installed_at":100,"install_method":"system_import",
                "asset_name":"","asset_sha256":"",
                "uninstall_command":format!("\"{}\" {code}",helper.display())
            }))
            .unwrap();
            app.install_scope = Some(InstallScope::ExternalInplace);
            state.db().unwrap().save_installed_app(&app).unwrap();
            let result = crate::installer::InstallEngine::uninstall_reviewed(
                &state,
                &app.app_id,
                None,
                false,
            )
            .await;
            match code {
                1602 => assert!(matches!(result, Ok(Outcome::Cancelled))),
                1603 => assert!(result.unwrap_err().to_string().contains("1603")),
                _ => assert!(matches!(result, Ok(Outcome::Done { .. }))),
            }
            assert_eq!(exe.exists(), code != 0);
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
            .block_on(uninstall_app_by_scope(&state, "owner/jbgit", None, false))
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
        let base = tempfile::tempdir().unwrap();
        let desktop = base.path().join("Desktop");
        let outside = base.path().join("Outside");
        fs::create_dir_all(&desktop).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let name_lnk = desktop.join("PicGo.lnk");
        let id_lnk = desktop.join("molunerfinnpicgo.lnk");
        let outside_lnk = outside.join("....evil.lnk");
        fs::write(&name_lnk, b"lnk").unwrap();
        fs::write(&id_lnk, b"lnk").unwrap();
        fs::write(&outside_lnk, b"lnk").unwrap();

        cleanup_desktop_shortcuts_in(&desktop, "PicGo", "molunerfinn/picgo", |_| false);
        assert!(name_lnk.exists() && id_lnk.exists());
        cleanup_desktop_shortcuts_in(&desktop, "PicGo", "molunerfinn/picgo", |_| true);
        assert!(!name_lnk.exists());
        assert!(!id_lnk.exists());
        assert!(outside_lnk.exists());

        assert!(validate_lnk_for_launch(r#"foo.lnk" & calc & ""#).is_err());
        let ok_lnk = desktop.join("Uninstall App.lnk");
        fs::write(&ok_lnk, b"lnk").unwrap();
        assert!(validate_lnk_for_launch(&ok_lnk.to_string_lossy()).is_ok());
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
