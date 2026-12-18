use super::SelfUpdateError;
use flate2::read::GzDecoder;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static STAGE_NONCE: AtomicU64 = AtomicU64::new(0);

/// 客户端更新安装交接结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Windows：已分离启动 NSIS 安装器，上层应立即退出当前进程。
    InstallerLaunched,
    /// macOS / Linux AppImage：已完成同卷/同文件系统原子替换，可随时重启新版本。
    ReadyToRestart,
    /// Linux `.deb`：已将安装包落盘至下载目录，需用户提权手动安装。
    ManualInstallRequired(PathBuf),
}

/// Windows NSIS 被动升级参数集（与 `packaging/windows/installer.nsi` 的 `/P` `/UPDATE` `/R` 开关约定一致）。
pub fn windows_installer_args() -> Vec<String> {
    vec!["/P".to_string(), "/UPDATE".to_string(), "/R".to_string()]
}

/// 从已验证的更新包执行当前平台的安装交接。
pub fn install_verified_update(
    verified_path: &Path,
    download_dir: Option<&Path>,
) -> Result<InstallOutcome, SelfUpdateError> {
    if !verified_path.is_file() {
        return Err(SelfUpdateError::Install(format!(
            "待安装更新包不存在: {}",
            verified_path.display()
        )));
    }

    #[cfg(target_os = "windows")]
    {
        let _ = download_dir;
        launch_windows_installer(verified_path)
    }

    #[cfg(target_os = "macos")]
    {
        let _ = download_dir;
        let exe = std::env::current_exe()?;
        let bundle = resolve_macos_app_bundle_from_exe(&exe)?;
        install_macos_bundle_into(verified_path, &bundle)
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(appimage) =
            std::env::var_os("APPIMAGE").filter(|v| !v.to_string_lossy().trim().is_empty())
        {
            install_linux_appimage_to(verified_path, Path::new(&appimage))
        } else {
            let dir = download_dir
                .map(Path::to_path_buf)
                .unwrap_or_else(crate::installer::paths::default_download_dir);
            stage_linux_deb_to(verified_path, &dir)
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = download_dir;
        Err(SelfUpdateError::UnsupportedPlatform(
            std::env::consts::OS.to_string(),
        ))
    }
}

#[cfg(target_os = "windows")]
fn launch_windows_installer(installer_path: &Path) -> Result<InstallOutcome, SelfUpdateError> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let args = windows_installer_args();
    std::process::Command::new(installer_path)
        .args(&args)
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map_err(|e| SelfUpdateError::Install(format!("分离启动 Windows 安装器失败: {e}")))?;

    Ok(InstallOutcome::InstallerLaunched)
}

/// 从当前可执行文件路径反推出所在 `.app` bundle 根目录（`<Name>.app/Contents/MacOS/<exe>`）。
pub fn resolve_macos_app_bundle_from_exe(exe_path: &Path) -> Result<PathBuf, SelfUpdateError> {
    let macos_dir = exe_path
        .parent()
        .ok_or_else(|| SelfUpdateError::Install("无法定位 macOS 可执行文件父目录".to_string()))?;
    let contents_dir = macos_dir.parent().ok_or_else(|| {
        SelfUpdateError::Install("可执行文件不在 macOS .app bundle 内".to_string())
    })?;
    let app_dir = contents_dir
        .parent()
        .ok_or_else(|| SelfUpdateError::Install("无法定位 macOS .app bundle 根目录".to_string()))?;

    let is_macos_layout = macos_dir.file_name() == Some(OsStr::new("MacOS"))
        && contents_dir.file_name() == Some(OsStr::new("Contents"))
        && app_dir.extension() == Some(OsStr::new("app"));

    if is_macos_layout {
        Ok(app_dir.to_path_buf())
    } else {
        Err(SelfUpdateError::Install(format!(
            "当前运行路径不在 .app bundle 内，无法原地替换: {}",
            exe_path.display()
        )))
    }
}

/// 在 `target_app` 同卷解压 `.app.tar.gz` 并原子替换当前 bundle（失败自动回滚）。
pub fn install_macos_bundle_into(
    archive_path: &Path,
    target_app: &Path,
) -> Result<InstallOutcome, SelfUpdateError> {
    let parent_dir = target_app.parent().ok_or_else(|| {
        SelfUpdateError::Install(format!("目标 .app 无父目录: {}", target_app.display()))
    })?;
    if !parent_dir.exists() {
        std::fs::create_dir_all(parent_dir)?;
    }

    let staging_dir = sibling_path(parent_dir, "yezi-self-update-stage");
    std::fs::create_dir_all(&staging_dir)?;
    let _stage_cleanup = DirCleanupGuard(Some(staging_dir.clone()));

    let staged_app = unpack_macos_app_tar_gz(archive_path, &staging_dir)?;
    swap_macos_bundle_with(&staged_app, target_app, |from, to| {
        std::fs::rename(from, to)
    })?;
    Ok(InstallOutcome::ReadyToRestart)
}

/// 将 `.app.tar.gz` 安全解压至 `staging_dir` 并定位其中的 `.app` 目录。
pub fn unpack_macos_app_tar_gz(
    archive_path: &Path,
    staging_dir: &Path,
) -> Result<PathBuf, SelfUpdateError> {
    let file = std::fs::File::open(archive_path)?;
    let gz = GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);
    unpack_tar_bundle_entries(&mut archive, staging_dir)?;
    locate_staged_app_bundle(staging_dir)
}

fn unpack_tar_bundle_entries<R: Read>(
    archive: &mut tar::Archive<R>,
    staging_dir: &Path,
) -> Result<(), SelfUpdateError> {
    let entries = archive
        .entries()
        .map_err(|e| SelfUpdateError::Install(format!("读取 .app.tar.gz 归档失败: {e}")))?;

    for entry_res in entries {
        let mut entry =
            entry_res.map_err(|e| SelfUpdateError::Install(format!("读取归档条目失败: {e}")))?;
        let raw_path = entry
            .path()
            .map_err(|e| SelfUpdateError::Install(format!("读取归档路径失败: {e}")))?
            .into_owned();
        if is_unsafe_tar_path(&raw_path) {
            return Err(SelfUpdateError::Install(format!(
                "更新归档包含非法路径穿越条目: {}",
                raw_path.display()
            )));
        }

        let rel: PathBuf = raw_path
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s),
                _ => None,
            })
            .collect();
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out_path = staging_dir.join(&rel);
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else if entry_type.is_file() {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out_file = std::fs::File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out_file)?;
            out_file.sync_all()?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = entry.header().mode().unwrap_or(0o644);
                let perm = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
                std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(perm))?;
            }
        } else if entry_type.is_symlink() {
            let link_target = entry
                .link_name()
                .map_err(|e| SelfUpdateError::Install(format!("读取符号链接目标失败: {e}")))?
                .ok_or_else(|| SelfUpdateError::Install("归档符号链接缺少目标".to_string()))?;
            if !is_safe_relative_symlink(&rel, &link_target) {
                return Err(SelfUpdateError::Install(format!(
                    "更新归档包含越界符号链接: {}",
                    raw_path.display()
                )));
            }
            #[cfg(unix)]
            {
                if let Some(parent) = out_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::os::unix::fs::symlink(link_target.as_ref(), &out_path)?;
            }
        } else {
            return Err(SelfUpdateError::Install(format!(
                "更新归档包含不支持的条目类型: {}",
                raw_path.display()
            )));
        }
    }
    Ok(())
}

fn is_unsafe_tar_path(path: &Path) -> bool {
    path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

fn is_safe_relative_symlink(entry_rel: &Path, target: &Path) -> bool {
    if target.is_absolute()
        || target
            .components()
            .any(|c| matches!(c, Component::RootDir | Component::Prefix(_)))
    {
        return false;
    }
    let mut depth: isize = entry_rel
        .parent()
        .map(|p| p.components().count() as isize)
        .unwrap_or(0);
    for comp in target.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(_) => depth += 1,
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

fn locate_staged_app_bundle(staging_dir: &Path) -> Result<PathBuf, SelfUpdateError> {
    for entry in std::fs::read_dir(staging_dir)?.flatten() {
        let path = entry.path();
        if path.extension() == Some(OsStr::new("app"))
            && std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir())
        {
            return Ok(path);
        }
    }
    if staging_dir.join("Contents").join("Info.plist").is_file() {
        return Ok(staging_dir.to_path_buf());
    }
    Err(SelfUpdateError::Install(
        "解压后的 macOS 更新归档内未发现有效 .app bundle".to_string(),
    ))
}

/// 原子替换目标 `.app`：先备份旧版再切入新版，切入失败则立即回滚并给出可定位错误。
pub fn swap_macos_bundle_with<F>(
    staged_app: &Path,
    target_app: &Path,
    mut rename_fn: F,
) -> Result<(), SelfUpdateError>
where
    F: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    let parent_dir = target_app.parent().ok_or_else(|| {
        SelfUpdateError::Install(format!("目标 .app 无父目录: {}", target_app.display()))
    })?;

    if !target_app.exists() {
        return rename_fn(staged_app, target_app).map_err(|e| {
            SelfUpdateError::Install(format!("提交新版 {} 失败: {e}", target_app.display()))
        });
    }

    let app_name = target_app
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "YeZi.app".to_string());
    let backup_app = sibling_path(parent_dir, &format!("{app_name}.bak"));

    rename_fn(target_app, &backup_app).map_err(|e| {
        SelfUpdateError::Install(format!(
            "备份旧版 {} 至 {} 失败: {e}",
            target_app.display(),
            backup_app.display()
        ))
    })?;

    if let Err(swap_err) = rename_fn(staged_app, target_app) {
        return match rename_fn(&backup_app, target_app) {
            Ok(()) => Err(SelfUpdateError::Install(format!(
                "替换新版 {} 失败，已回滚旧版本: {swap_err}",
                target_app.display()
            ))),
            Err(restore_err) => Err(SelfUpdateError::Install(format!(
                "替换新版 {} 失败 ({swap_err})，且回滚旧版本失败 ({restore_err})；旧版本备份保留在 {}",
                target_app.display(),
                backup_app.display()
            ))),
        };
    }

    let _ = std::fs::remove_dir_all(&backup_app);
    Ok(())
}

/// Linux AppImage 更新：在 `$APPIMAGE` 同目录下写临时文件、赋 `0o755` 并原子 `rename` 覆盖。
pub fn install_linux_appimage_to(
    downloaded_path: &Path,
    appimage_path: &Path,
) -> Result<InstallOutcome, SelfUpdateError> {
    if appimage_path.as_os_str().is_empty() {
        return Err(SelfUpdateError::Install("APPIMAGE 路径为空".to_string()));
    }
    let parent_dir = appimage_path.parent().ok_or_else(|| {
        SelfUpdateError::Install(format!(
            "APPIMAGE 路径缺少父目录: {}",
            appimage_path.display()
        ))
    })?;
    if !parent_dir.exists() {
        std::fs::create_dir_all(parent_dir)?;
    }

    let tmp_path = sibling_path(parent_dir, "yezi-appimage-update.tmp");
    let copy_res = (|| -> Result<(), SelfUpdateError> {
        let mut src = std::fs::File::open(downloaded_path)?;
        let mut dst = std::fs::File::create(&tmp_path)?;
        std::io::copy(&mut src, &mut dst)?;
        dst.sync_all()?;
        drop(dst);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o755))?;
        }

        std::fs::rename(&tmp_path, appimage_path)?;
        Ok(())
    })();

    if let Err(err) = copy_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(SelfUpdateError::Install(format!(
            "替换 AppImage {} 失败: {err}",
            appimage_path.display()
        )));
    }

    let _ = std::fs::remove_file(downloaded_path);
    Ok(InstallOutcome::ReadyToRestart)
}

/// Linux `.deb` 更新：落盘至下载目录并返回 [`InstallOutcome::ManualInstallRequired`]。
pub fn stage_linux_deb_to(
    downloaded_path: &Path,
    download_dir: &Path,
) -> Result<InstallOutcome, SelfUpdateError> {
    std::fs::create_dir_all(download_dir)?;
    let file_name = downloaded_path
        .file_name()
        .ok_or_else(|| SelfUpdateError::Install("更新包文件名无效".to_string()))?;
    let dest_path = download_dir.join(file_name);

    if downloaded_path != dest_path && std::fs::rename(downloaded_path, &dest_path).is_err() {
        // Cross-filesystem handoff: keep the old destination (if any) and the
        // verified cache file until a complete copy can be published atomically.
        let temp_path = sibling_path(download_dir, "yezi-deb-update.tmp");
        let mut dst = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        let copy_result = (|| {
            let mut src = std::fs::File::open(downloaded_path)?;
            std::io::copy(&mut src, &mut dst)?;
            dst.sync_all()?;
            drop(dst);
            std::fs::rename(&temp_path, &dest_path)
        })();
        if let Err(error) = copy_result {
            let _ = std::fs::remove_file(&temp_path);
            return Err(error.into());
        }
        let _ = std::fs::remove_file(downloaded_path);
    }

    Ok(InstallOutcome::ManualInstallRequired(dest_path))
}

/// 解析重启当前应用的 `(可执行程序, 参数列表)`（供单元测试跨平台锁定）。
pub fn resolve_relaunch_command(
    exe: &Path,
    appimage: Option<&OsStr>,
    os: &str,
) -> (PathBuf, Vec<String>) {
    if os == "macos" {
        if let Ok(bundle) = resolve_macos_app_bundle_from_exe(exe) {
            return (
                PathBuf::from("open"),
                vec!["-n".to_string(), bundle.to_string_lossy().into_owned()],
            );
        }
    }
    if os == "linux" {
        if let Some(raw) = appimage.filter(|v| !v.to_string_lossy().trim().is_empty()) {
            return (PathBuf::from(raw), Vec::new());
        }
    }
    (exe.to_path_buf(), Vec::new())
}

/// 分离拉起当前应用的最新副本（macOS 经 `open -n <.app>`、Linux AppImage 优先 `$APPIMAGE`）。
pub fn relaunch_current_app() -> Result<(), SelfUpdateError> {
    let exe = std::env::current_exe()?;
    let appimage = std::env::var_os("APPIMAGE");
    let (program, args) = resolve_relaunch_command(&exe, appimage.as_deref(), std::env::consts::OS);

    spawn_relaunch_command(&program, &args)?;
    Ok(())
}

pub(super) fn spawn_relaunch_command(
    program: &Path,
    args: &[String],
) -> Result<std::process::Child, SelfUpdateError> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }

    cmd.spawn()
        .map_err(|e| SelfUpdateError::Install(format!("重启应用失败: {e}")))
}

fn sibling_path(parent: &Path, label: &str) -> PathBuf {
    let nonce = STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(".{label}.{}.{}", std::process::id(), nonce))
}

struct DirCleanupGuard(Option<PathBuf>);

impl Drop for DirCleanupGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
