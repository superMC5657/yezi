#![cfg(any(target_os = "macos", test))]

#[cfg(any(target_os = "macos", all(test, unix)))]
use super::InstallOutcome;
#[cfg(any(target_os = "macos", all(test, unix)))]
mod pkg;
#[cfg(any(target_os = "macos", all(test, unix)))]
mod pkg_archive;
use crate::installer::inplace::preflight_parent_writable;
use crate::installer::portable::unpack_archive_to_staging;
use crate::installer::AssetKind;
#[cfg(target_os = "macos")]
pub(in crate::installer) use pkg::{pkg_archive_evidence, pkg_candidates, pkg_owner_evidence};
use std::path::{Path, PathBuf};

/// macOS `.app` 安装/更新结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledBundleResult {
    pub bundle_path: PathBuf,
    pub detected_version: Option<String>,
    pub backup: Option<PathBuf>,
    pub proof: Option<String>,
}

/// 选择 macOS 首次安装应用目录：`/Applications` 可写优先，否则自动降级并创建 `~/Applications`。
pub fn choose_fresh_macos_apps_dir(sys_apps: &Path, user_apps: &Path) -> PathBuf {
    if preflight_parent_writable(sys_apps).is_ok() {
        return sys_apps.to_path_buf();
    }
    let _ = crate::installer::single_file::ensure_dir(user_apps);
    user_apps.to_path_buf()
}

/// 返回当前宿主默认的 macOS 应用安装目录（`/Applications` 或降级 `~/Applications`）。
pub fn default_fresh_macos_apps_dir() -> PathBuf {
    let sys_apps = PathBuf::from("/Applications");
    let user_apps = crate::installer::paths::user_home_dir()
        .map(|h| h.join("Applications"))
        .unwrap_or_else(|| PathBuf::from("/Applications"));
    choose_fresh_macos_apps_dir(&sys_apps, &user_apps)
}

/// macOS PKG 拉起 argv 纯函数（真实实现为 `open -W`）。
pub fn pkg_open_argv(path: &Path) -> Vec<String> {
    vec![
        "/usr/bin/open".to_string(),
        "-W".to_string(),
        path.to_string_lossy().to_string(),
    ]
}

/// DMG 挂载 argv 纯函数。
pub fn dmg_attach_argv(path: &Path) -> Vec<String> {
    vec![
        "hdiutil".to_string(),
        "attach".to_string(),
        "-nobrowse".to_string(),
        "-readonly".to_string(),
        path.to_string_lossy().to_string(),
    ]
}

/// DMG 卸载 argv 纯函数。
pub fn dmg_detach_argv(volume: &Path) -> Vec<String> {
    vec![
        "hdiutil".to_string(),
        "detach".to_string(),
        volume.to_string_lossy().to_string(),
        "-force".to_string(),
    ]
}

/// DMG 拷贝 argv 纯函数（`cp -R <src_app> <dst_app>`）。
pub fn dmg_copy_argv(src_app: &Path, dst_app: &Path) -> Vec<String> {
    vec![
        "cp".to_string(),
        "-R".to_string(),
        src_app.to_string_lossy().to_string(),
        dst_app.to_string_lossy().to_string(),
    ]
}

/// 挂载卷或解压暂存目录内的 `.app` 包探测：以 `symlink_metadata` 判定真实目录，
/// 符号链接（可指向外部任意目录）一律不认作应用包。
pub fn find_app_bundle(volume: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(volume).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("app") {
            continue;
        }
        let is_real_dir = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_dir())
            .unwrap_or(false);
        if is_real_dir {
            return Some(path);
        }
    }
    None
}

/// 从 `.app/Contents/Info.plist` 读取静态版本号（XML 全平台可读，macOS 额外支持二进制 plist）。
pub fn read_macos_bundle_version(bundle_path: &Path) -> Option<String> {
    yezi_scanner::macos::read_info_plist(&bundle_path.join("Contents/Info.plist"))
        .and_then(|m| m.version_string().map(str::to_owned))
}

#[cfg(any(target_os = "macos", test))]
#[allow(dead_code)]
struct DmgMountGuard {
    volume: Option<PathBuf>,
    #[cfg(test)]
    on_detach: Option<std::sync::Arc<dyn Fn(Vec<String>) + Send + Sync>>,
}

#[cfg(any(target_os = "macos", test))]
#[allow(dead_code)]
impl DmgMountGuard {
    #[cfg(target_os = "macos")]
    fn new(volume: PathBuf) -> Self {
        Self {
            volume: Some(volume),
            #[cfg(test)]
            on_detach: None,
        }
    }

    #[cfg(test)]
    fn with_detach_hook(
        volume: PathBuf,
        on_detach: std::sync::Arc<dyn Fn(Vec<String>) + Send + Sync>,
    ) -> Self {
        Self {
            volume: Some(volume),
            on_detach: Some(on_detach),
        }
    }

    #[cfg(target_os = "macos")]
    fn volume(&self) -> &Path {
        self.volume.as_deref().unwrap_or_else(|| Path::new(""))
    }

    async fn detach(mut self) {
        if let Some(volume) = self.volume.take() {
            let argv = dmg_detach_argv(&volume);
            #[cfg(test)]
            if let Some(cb) = self.on_detach.take() {
                cb(argv);
                #[cfg(target_os = "macos")]
                return;
            }
            #[cfg(target_os = "macos")]
            let _ = super::run_argv(&argv).await;
        }
    }
}

#[cfg(any(target_os = "macos", test))]
impl Drop for DmgMountGuard {
    fn drop(&mut self) {
        let Some(volume) = self.volume.take() else {
            return;
        };
        let argv = dmg_detach_argv(&volume);
        #[cfg(test)]
        if let Some(cb) = self.on_detach.take() {
            cb(argv);
            #[cfg(target_os = "macos")]
            return;
        }
        #[cfg(target_os = "macos")]
        let _ = std::thread::Builder::new()
            .name("dmg-detach".to_string())
            .spawn(move || {
                if let Some((prog, args)) = argv.split_first() {
                    let _ = std::process::Command::new(prog).args(args).status();
                }
            });
    }
}

/// Only the install engine can supply the original DB-bound bundle identity.
#[derive(Default)]
pub(in crate::installer) struct Placement {
    pub app_id: String,
    #[cfg(unix)]
    pub journal: crate::installer::review::Previous,
    pub old: Option<(yezi_model::models::InstalledApp, String)>,
    #[cfg(all(test, unix))]
    pub fixture_root: Option<PathBuf>,
}

async fn stage_and_swap_app_bundle<F, Fut>(
    src_app: &Path,
    apps_dir: &Path,
    app_name: &std::ffi::OsStr,
    placement: Placement,
    copy_fn: F,
) -> Result<(PathBuf, Option<PathBuf>, Option<String>), String>
where
    F: FnOnce(PathBuf, PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    // Preserve the installed name, including a directory renamed by the owner.
    // Bundle identity, not the archive directory name, is checked before exchange.
    if Path::new(app_name).file_name() != Some(app_name) {
        return Err("无效的暂存应用包名称".into());
    }
    let dest_app = placement
        .old
        .as_ref()
        .map(|(app, _)| PathBuf::from(&app.install_path))
        .unwrap_or_else(|| apps_dir.join(app_name));
    if dest_app.parent() != Some(apps_dir)
        || !dest_app
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        return Err("无效应用包目标".into());
    }
    if let Some((app, _)) = &placement.old {
        if app.app_id != placement.app_id {
            return Err("升级包的原安装位置或名称不同，未替换原应用".into());
        }
    }
    use crate::installer::{blocking_io::StagedDirectory, run_blocking};
    let guard = crate::installer::coordination::current_guard();
    if let Some(guard) = guard.clone() {
        let dest = dest_app.clone();
        run_blocking(move || -> Result<(), String> {
            guard.lock_path(&dest)?;
            guard.invalidate()
        })
        .await
        .map_err(|e| e.to_string())??;
    } else if !placement.app_id.is_empty() {
        return Err("缺少应用安装锁".into());
    }
    let stage = StagedDirectory::in_dir(apps_dir.to_owned(), ".yezi-stage-")
        .await
        .map_err(|e| e.to_string())?;
    let staged = stage.path().join(app_name);
    if let Err(error) = stage
        .scope(copy_fn(src_app.to_owned(), staged.clone()))
        .await
    {
        stage.close().await;
        return Err(error);
    }
    let result = stage
        .scope(run_blocking(move || {
            let _hold = guard;
            #[cfg(unix)]
            {
                validate_staged_bundle_links(&staged)?;
                let update = placement
                    .old
                    .as_ref()
                    .map(|(app, proof)| (app, proof.as_str()));
                #[cfg(test)]
                if let Some(root) = placement.fixture_root.as_deref() {
                    return crate::installer::bundle::publish_in_fixture(
                        &staged,
                        &dest_app,
                        update,
                        &placement.app_id,
                        root,
                        &placement.journal,
                    )
                    .map(|(backup, proof)| (dest_app, backup, proof))
                    .map_err(|error| error.to_string());
                }
                crate::installer::bundle::publish(
                    &staged,
                    &dest_app,
                    update,
                    &placement.app_id,
                    &placement.journal,
                )
                .map(|(backup, proof)| (dest_app, backup, proof))
                .map_err(|e| e.to_string())
            }
            #[cfg(not(unix))]
            {
                // Only compiled for cross-platform fixture tests, never for a native macOS installation.
                crate::installer::portable::move_directory_without_replacement(&staged, &dest_app)
                    .map_err(|e| e.to_string())?;
                Ok((dest_app, None, None))
            }
        }))
        .await
        .map_err(|e| e.to_string());
    stage.close().await;
    result?
}

/// The system DMG copier and the archive copier share this read-only gate
/// after staging and before anything can replace an installed bundle. Inspect
/// link components individually: never follow a chain outside the staged app.
#[cfg(unix)]
fn validate_staged_bundle_links(root: &Path) -> Result<(), String> {
    use std::{collections::VecDeque, ffi::OsString, fs, os::unix::ffi::OsStrExt, path::Component};
    const INVALID: &str = "应用包链接终点不明确或不在包内";
    fn relative(target: &Path) -> Result<VecDeque<OsString>, String> {
        if target.as_os_str().is_empty() {
            return Err(INVALID.into());
        }
        let mut parts = target
            .components()
            .map(|p| match p {
                Component::Normal(s) => Ok(s.to_owned()),
                Component::CurDir => Ok(".".into()),
                Component::ParentDir => Ok("..".into()),
                _ => Err(INVALID.to_owned()),
            })
            .collect::<Result<VecDeque<_>, _>>()?;
        // Path::components elides trailing separators/dots, but the system
        // requires a directory. Carry that condition through every link hop.
        let raw = target.as_os_str().as_bytes();
        if raw.ends_with(b"/") || raw.ends_with(b"/.") {
            parts.push_back(".".into());
        }
        Ok(parts)
    }
    fn resolve(root: &Path, link: &Path, target: &Path) -> Result<(), String> {
        let parent = link.parent().ok_or(INVALID)?;
        let mut path = parent.to_path_buf();
        let mut pending = relative(target)?;
        let mut budget = 64;
        while let Some(part) = pending.pop_front() {
            if part == "." {
                continue;
            }
            if part == ".." {
                if !path.pop() {
                    return Err(INVALID.into());
                }
                continue;
            }
            let next = path.join(&part);
            let meta = fs::symlink_metadata(root.join(&next)).map_err(|_| INVALID)?;
            if meta.file_type().is_symlink() {
                budget -= 1;
                if budget == 0 {
                    return Err(INVALID.into());
                }
                let mut replacement =
                    relative(&fs::read_link(root.join(&next)).map_err(|_| INVALID)?)?;
                replacement.append(&mut pending);
                pending = replacement;
            } else {
                if !meta.is_dir() && (!meta.is_file() || !pending.is_empty()) {
                    return Err(INVALID.into());
                }
                path = next;
            }
        }
        if path.as_os_str().is_empty() || parent.starts_with(path) {
            return Err(INVALID.into());
        }
        Ok(())
    }
    if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("未得到可核对的真实应用包目录".into());
    }
    let mut directories = vec![PathBuf::new()];
    while let Some(dir) = directories.pop() {
        for entry in fs::read_dir(root.join(&dir)).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let rel = dir.join(entry.file_name());
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                directories.push(rel);
            } else if kind.is_symlink() {
                let target = fs::read_link(entry.path()).map_err(|e| e.to_string())?;
                resolve(root, &rel, &target)?;
            } else if !kind.is_file() {
                return Err("应用包包含不支持的文件类型".into());
            }
        }
    }
    Ok(())
}

fn copy_dir_recursive_sync(src: &Path, dst: &Path) -> Result<(), String> {
    fn copy(
        src: &Path,
        dst: &Path,
        rel: &Path,
        links: &mut Vec<(PathBuf, PathBuf)>,
    ) -> std::io::Result<()> {
        use std::fs;
        fs::create_dir(dst.join(rel))?;
        for entry in fs::read_dir(src.join(rel))? {
            let entry = entry?;
            let child = rel.join(entry.file_name());
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if meta.is_dir() {
                copy(src, dst, &child, links)?;
            } else if meta.is_file() {
                fs::copy(&path, dst.join(&child))?;
            } else if meta.file_type().is_symlink() {
                links.push((child, fs::read_link(path)?));
            } else {
                return Err(std::io::Error::other("应用包包含不支持的文件类型"));
            }
        }
        Ok(())
    }
    let mut links = Vec::new();
    copy(src, dst, Path::new(""), &mut links).map_err(|e| e.to_string())?;
    super::super::portable::materialize_bundle_links(dst, links)
}

/// 若归档顶层包含 `.app` 包，则解包并原子安装/替换到指定父目录；未包含 `.app` 时返回 `Ok(None)` 以便调用方回退便携目录安装。
pub(in crate::installer) async fn try_install_app_archive_into(
    archive_path: &Path,
    archive_kind: &AssetKind,
    target_parent_dir: &Path,
    placement: Placement,
) -> Result<Option<InstalledBundleResult>, String> {
    use crate::installer::{blocking_io::StagedDirectory, run_blocking};
    let unpack_guard = StagedDirectory::create().await.map_err(|e| e.to_string())?;
    let archive_owned = archive_path.to_owned();
    let kind_owned = archive_kind.clone();
    let unpack_path = unpack_guard.path().to_owned();
    let parent = target_parent_dir.to_owned();
    let found = unpack_guard
        .scope(run_blocking(move || -> Result<_, String> {
            let promote_dir = unpack_archive_to_staging(&archive_owned, &kind_owned, &unpack_path)?;
            let Some(src_app) = find_app_bundle(&promote_dir) else {
                return Ok(None);
            };
            let app_name = src_app
                .file_name()
                .ok_or("无法获取 .app 目录名称")?
                .to_os_string();
            crate::installer::single_file::ensure_dir(&parent)?;
            preflight_parent_writable(&parent)?;
            Ok(Some((src_app, app_name)))
        }))
        .await
        .map_err(|e| e.to_string())??;
    let Some((src_app, app_name)) = found else {
        unpack_guard.close().await;
        return Ok(None);
    };
    let source_lease = unpack_guard.clone();

    let result = stage_and_swap_app_bundle(
        &src_app,
        target_parent_dir,
        &app_name,
        placement,
        |src, dst| async move {
            run_blocking(move || {
                let _source = source_lease;
                copy_dir_recursive_sync(&src, &dst)
            })
            .await
            .map_err(|e| e.to_string())?
        },
    )
    .await;
    unpack_guard.close().await;
    let (dest_bundle, backup, proof) = result?;
    let detected_version = observe_bundle_version(&dest_bundle).await?;

    Ok(Some(InstalledBundleResult {
        bundle_path: dest_bundle,
        backup,
        proof,
        detected_version,
    }))
}

/// 从 `.app.zip` / `.app.tar.*` 解包并原子安装/替换 `.app` 包到指定父目录（跨平台可单测）。
pub(in crate::installer) async fn install_app_archive_into(
    archive_path: &Path,
    archive_kind: &AssetKind,
    target_parent_dir: &Path,
    placement: Placement,
) -> Result<InstalledBundleResult, String> {
    try_install_app_archive_into(archive_path, archive_kind, target_parent_dir, placement)
        .await?
        .ok_or_else(|| "归档内未发现有效的 .app 应用程序包".to_string())
}

/// macOS DMG 安装体（新装优先 `/Applications`，无权自动降级 `~/Applications`）。
#[cfg(target_os = "macos")]
pub async fn install_dmg(installer_path: &Path) -> Result<InstallOutcome, String> {
    let res = install_dmg_into(installer_path, None, Placement::default()).await?;
    Ok(InstallOutcome::Installed(format!(
        "已成功解包并安装至 {}",
        res.bundle_path.display()
    )))
}

/// macOS DMG 目标感知安装/原地替换。
#[cfg(target_os = "macos")]
pub(in crate::installer) async fn install_dmg_into(
    installer_path: &Path,
    target_parent_dir: Option<&Path>,
    placement: Placement,
) -> Result<InstalledBundleResult, String> {
    let attach_argv = dmg_attach_argv(installer_path);
    let (attach_prog, attach_args) = attach_argv
        .split_first()
        .ok_or_else(|| "空 argv：拒绝执行".to_string())?;
    let attach_output = tokio::process::Command::new(attach_prog)
        .args(attach_args)
        .output()
        .await
        .map_err(|e| format!("挂载 DMG 镜像失败: {}", e))?;

    if !attach_output.status.success() {
        let err = String::from_utf8_lossy(&attach_output.stderr);
        return Err(format!("挂载 DMG 镜像失败: {}", err));
    }

    let stdout_str = String::from_utf8_lossy(&attach_output.stdout);
    let mount_point = stdout_str
        .lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('\t').collect();
            parts.last().map(|p| p.trim())
        })
        .find(|p| p.starts_with("/Volumes/"))
        .map(PathBuf::from);

    let Some(volume_path) = mount_point else {
        return Err("无法从 hdiutil 输出中探测到挂载卷路径".to_string());
    };
    let mount = DmgMountGuard::new(volume_path);

    let volume = mount.volume().to_owned();
    let Some(target_app) = crate::installer::run_blocking(move || find_app_bundle(&volume))
        .await
        .map_err(|e| e.to_string())?
    else {
        mount.detach().await;
        return Err("DMG 挂载卷内未发现有效 .app 应用程序包".to_string());
    };

    let app_name = target_app
        .file_name()
        .ok_or_else(|| "无法获取 .app 目录名称".to_string())?
        .to_os_string();
    let custom = target_parent_dir.map(Path::to_owned);
    let dest_parent = crate::installer::run_blocking(move || -> Result<_, String> {
        let dest = match custom {
            Some(dir) => {
                crate::installer::single_file::ensure_dir(&dir)?;
                dir
            }
            None => default_fresh_macos_apps_dir(),
        };
        crate::installer::single_file::checked_dir(&dest)?;
        preflight_parent_writable(&dest)?;
        Ok(dest)
    })
    .await
    .map_err(|e| e.to_string())??;

    let app_name_for_err = app_name.to_string_lossy().to_string();
    let dest_parent_for_err = dest_parent.display().to_string();
    let install_res = stage_and_swap_app_bundle(
        &target_app,
        &dest_parent,
        &app_name,
        placement,
        |src, dst| async move {
            let copy_argv = dmg_copy_argv(&src, &dst);
            let cp_status = super::run_argv(&copy_argv)
                .await
                .map_err(|e| format!("拷贝应用至 {} 失败: {}", dest_parent_for_err, e))?;
            if cp_status.success() {
                Ok(())
            } else {
                Err(format!(
                    "拷贝应用至 {}/{} 失败",
                    dest_parent_for_err, app_name_for_err
                ))
            }
        },
    )
    .await;

    mount.detach().await;
    let (dest_bundle, backup, proof) = install_res?;

    let detected_version = observe_bundle_version(&dest_bundle).await?;

    Ok(InstalledBundleResult {
        bundle_path: dest_bundle,
        backup,
        proof,
        detected_version,
    })
}

async fn observe_bundle_version(path: &Path) -> Result<Option<String>, String> {
    let path = path.to_owned();
    crate::installer::run_blocking(move || read_macos_bundle_version(&path))
        .await
        .map_err(|e| e.to_string())
}

/// macOS PKG 安装体。
#[cfg(target_os = "macos")]
pub async fn install_pkg(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    let argv = pkg_open_argv(installer_path);
    pkg_open_result(super::run_argv(&argv).await)
}

#[cfg(any(target_os = "macos", all(test, unix)))]
fn pkg_open_result(
    status: Result<std::process::ExitStatus, String>,
) -> crate::AppResult<InstallOutcome> {
    let status =
        status.map_err(|e| crate::AppError::new(format!("拉起 macOS PKG 安装器失败: {}", e)))?;
    if status.success() {
        Ok(InstallOutcome::Installed(
            "系统安装向导已退出，正在核对安装结果".to_string(),
        ))
    } else {
        Err(crate::AppError::InstallNeedsVerification)
    }
}

#[cfg(all(test, unix))]
#[test]
fn pkg_open_only_reports_handoff_and_an_unambiguous_spawn_failure() {
    use std::process::Command;
    let run = |arg| {
        Command::new("/bin/sh")
            .args(["-c", arg])
            .status()
            .map_err(|e| e.to_string())
    };
    assert!(
        matches!(pkg_open_result(run("exit 0")),Ok(InstallOutcome::Installed(s)) if s.contains("正在核对"))
    );
    assert!(matches!(
        pkg_open_result(run("exit 1")),
        Err(crate::AppError::InstallNeedsVerification)
    ));
    assert!(matches!(
        pkg_open_result(run("kill -TERM $$")),
        Err(crate::AppError::InstallNeedsVerification)
    ));
    let t = tempfile::tempdir().unwrap();
    let missing = Command::new(t.path().join("never-installed"))
        .status()
        .map_err(|e| e.to_string());
    let failure = pkg_open_result(missing).unwrap_err();
    assert!(failure.to_string().contains("拉起") && !failure.is_cancelled());
}

#[cfg(test)]
mod app_bundle_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn finds_real_app_directory_and_ignores_plain_files() {
        let vol = tempfile::tempdir().unwrap();
        std::fs::write(vol.path().join("Fake.app"), b"not a dir").unwrap();
        assert_eq!(find_app_bundle(vol.path()), None);
        std::fs::create_dir(vol.path().join("Real.app")).unwrap();
        assert_eq!(
            find_app_bundle(vol.path()),
            Some(vol.path().join("Real.app"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_app_bundle_is_rejected() {
        let vol = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), vol.path().join("Evil.app")).unwrap();
        assert_eq!(find_app_bundle(vol.path()), None);
    }

    #[test]
    fn choose_fresh_macos_apps_dir_falls_back_when_sys_unwritable() {
        let dir = yezi_net::test_support::private_tempdir();
        let missing_sys = dir.path().join("MissingApplications");
        let user_apps = dir.path().join("UsersMe").join("Applications");
        let chosen = choose_fresh_macos_apps_dir(&missing_sys, &user_apps);
        assert_eq!(chosen, user_apps);
        assert!(user_apps.is_dir());

        let writable_sys = dir.path().join("SysApplications");
        std::fs::create_dir_all(&writable_sys).unwrap();
        assert_eq!(
            choose_fresh_macos_apps_dir(&writable_sys, &user_apps),
            writable_sys
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn tar_framework_preserves_relative_chain_after_staging_and_publication() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = yezi_net::test_support::private_tempdir();
        let archive = tmp.path().join("Kit.app.tar.gz");
        let out = flate2::write::GzEncoder::new(
            std::fs::File::create(&archive).unwrap(),
            flate2::Compression::default(),
        );
        let mut writer = tar::Builder::new(out);
        let fw = "Kit.app/Contents/Frameworks/Kit.framework";
        for (name, target) in [
            (format!("{fw}/Kit"), "Versions/Current/Kit"),
            (format!("{fw}/Versions/Current"), "A"),
        ] {
            let mut head = tar::Header::new_gnu();
            head.set_entry_type(tar::EntryType::Symlink);
            head.set_mode(0o777);
            head.set_size(0);
            writer.append_link(&mut head, name, target).unwrap();
        }
        let mut head = tar::Header::new_gnu();
        head.set_size(3);
        head.set_mode(0o755);
        head.set_cksum();
        writer
            .append_data(&mut head, format!("{fw}/Versions/A/Kit"), &b"lib"[..])
            .unwrap();
        writer.into_inner().unwrap().finish().unwrap();
        let dst = tmp.path().join("Apps");
        let installed = install_app_archive_into(
            &archive,
            &AssetKind::PortableTarball,
            &dst,
            Placement::default(),
        )
        .await
        .unwrap();
        let key = installed
            .bundle_path
            .join("Contents/Frameworks/Kit.framework");
        assert_eq!(
            std::fs::read_link(key.join("Kit")).unwrap(),
            Path::new("Versions/Current/Kit")
        );
        assert_eq!(
            std::fs::read_link(key.join("Versions/Current")).unwrap(),
            Path::new("A")
        );
        assert_eq!(std::fs::read(key.join("Kit")).unwrap(), b"lib");
        assert_ne!(
            key.join("Kit").metadata().unwrap().permissions().mode() & 0o111,
            0
        );
    }
    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore = "run scripts/test-macos-framework-archive.sh on macOS"]
    async fn publish_signed_framework_for_native_signature_and_loader_checks() {
        let root = std::path::PathBuf::from(std::env::var_os("YEZI_TEST_FRAMEWORK_ROOT").unwrap());
        for (extension, kind, destination) in [
            ("zip", AssetKind::PortableZip, "published-zip"),
            ("tar.gz", AssetKind::PortableTarball, "published-tar"),
        ] {
            let bundle = install_app_archive_into(
                &root.join(format!("Sample.app.{extension}")),
                &kind,
                &root.join(destination),
                Placement::default(),
            )
            .await
            .unwrap();
            assert_eq!(bundle.detected_version.as_deref(), Some("1.0"));
            let framework = bundle.bundle_path.join("Contents/Frameworks/Kit.framework");
            assert_eq!(
                std::fs::read_link(framework.join("Kit")).unwrap(),
                Path::new("Versions/Current/Kit")
            );
            assert_eq!(
                std::fs::read_link(framework.join("Versions/Current")).unwrap(),
                Path::new("A")
            );
            assert_eq!(
                std::fs::read_link(framework.join("Resources")).unwrap(),
                Path::new("Versions/Current/Resources")
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn incomplete_framework_chain_cannot_publish_over_the_existing_bundle() {
        let temp = yezi_net::test_support::private_tempdir();
        let root = temp.path().join("Applications");
        let original = root.join("Foo.app/Contents/MacOS/Foo");
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        std::fs::write(&original, b"existing app bytes").unwrap();
        let archive = temp.path().join("Foo.app.zip");
        let file = std::fs::File::create(&archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        let fw = "Foo.app/Contents/Frameworks/Kit.framework";
        zip.add_symlink(format!("{fw}/Kit"), "Versions/Current/Kit", opts)
            .unwrap();
        // An ordinary packaging mistake: Current points at an omitted version.
        zip.add_symlink(format!("{fw}/Versions/Current"), "B", opts)
            .unwrap();
        zip.start_file(format!("{fw}/Versions/A/Kit"), opts)
            .unwrap();
        zip.write_all(b"the only version shipped").unwrap();
        zip.start_file("Foo.app/Contents/MacOS/Foo", opts).unwrap();
        zip.write_all(b"new app bytes").unwrap();
        zip.finish().unwrap();
        let result = install_app_archive_into(
            &archive,
            &AssetKind::PortableZip,
            &root,
            super::Placement::default(),
        )
        .await
        .unwrap_err();
        assert!(
            result.contains("链接") || result.contains("link"),
            "{result}"
        );
        assert_eq!(std::fs::read(&original).unwrap(), b"existing app bytes");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn malformed_framework_tar_preserves_published_bundle_and_neighbor() {
        let temp = yezi_net::test_support::private_tempdir();
        let root = temp.path().join("Applications");
        let original = root.join("Foo.app/Contents/MacOS/Foo");
        let neighbor = root.join("unrelated.txt");
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        std::fs::write(&original, b"existing app bytes").unwrap();
        std::fs::write(&neighbor, b"user's unchanged file").unwrap();

        for (name, links, reason) in [
            (
                "wrong-version-alias.tar.gz",
                [("Current", "B"), ("B", "Current")],
                "无法还原的链接链",
            ),
            (
                "duplicate-version-alias.tar.gz",
                [("Current", "A"), ("Current", "B")],
                "链接与其他项目冲突",
            ),
        ] {
            let archive = temp.path().join(name);
            let out = flate2::write::GzEncoder::new(
                std::fs::File::create(&archive).unwrap(),
                flate2::Compression::default(),
            );
            let mut tar = tar::Builder::new(out);
            let versions = "Foo.app/Contents/Frameworks/Kit.framework/Versions";
            let mut header = tar::Header::new_gnu();
            header.set_size(3);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(&mut header, format!("{versions}/A/Kit"), &b"lib"[..])
                .unwrap();
            tar.append_data(&mut header, "Foo.app/Contents/MacOS/Foo", &b"new"[..])
                .unwrap();
            for (leaf, target) in links {
                let mut header = tar::Header::new_gnu();
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_mode(0o777);
                header.set_size(0);
                tar.append_link(&mut header, format!("{versions}/{leaf}"), target)
                    .unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap();
            // An extraction diagnostic, not a destination-name collision,
            // must prevent either broken input from reaching publication.
            let err = install_app_archive_into(
                &archive,
                &AssetKind::PortableTarball,
                &root,
                Placement::default(),
            )
            .await
            .unwrap_err();
            assert!(err.contains(reason), "{name}: {err}");
            assert_eq!(std::fs::read(&original).unwrap(), b"existing app bytes");
            assert_eq!(std::fs::read(&neighbor).unwrap(), b"user's unchanged file");
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        }
    }

    #[tokio::test]
    async fn archive_collision_retains_old_bundle_and_fresh_install_reads_version() {
        let dir = yezi_net::test_support::private_tempdir();
        let user_apps = dir.path().join("UserApps");
        let v1_app = user_apps.join("Foo.app");
        std::fs::create_dir_all(v1_app.join("Contents")).unwrap();
        std::fs::write(v1_app.join("Contents").join("old"), b"v1").unwrap();

        let archive_path = dir.path().join("Foo.app.zip");
        {
            let f = std::fs::File::create(&archive_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Foo.app/Contents/Info.plist", opts).unwrap();
            zw.write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <plist version="1.0"><dict>
                <key>CFBundleShortVersionString</key><string>2.4.1</string>
                </dict></plist>"#,
            )
            .unwrap();
            zw.start_file("Foo.app/Contents/MacOS/Foo", opts).unwrap();
            zw.write_all(b"bin-v2").unwrap();
            #[cfg(unix)]
            {
                let fw = "Foo.app/Contents/Frameworks/Kit.framework";
                zw.add_symlink(format!("{fw}/Kit"), "Versions/Current/Kit", opts)
                    .unwrap();
                zw.add_symlink(format!("{fw}/Versions/Current"), "A", opts)
                    .unwrap();
                zw.start_file(format!("{fw}/Versions/A/Kit"), opts.unix_permissions(0o755))
                    .unwrap();
                zw.write_all(b"framework").unwrap();
            }
            zw.finish().unwrap();
        }

        assert!(install_app_archive_into(
            &archive_path,
            &AssetKind::PortableZip,
            &user_apps,
            super::Placement::default()
        )
        .await
        .is_err());
        assert_eq!(std::fs::read(v1_app.join("Contents/old")).unwrap(), b"v1");
        let fresh = dir.path().join("FreshApps");
        let res = install_app_archive_into(
            &archive_path,
            &AssetKind::PortableZip,
            &fresh,
            super::Placement::default(),
        )
        .await
        .unwrap();

        let v1_app = fresh.join("Foo.app");
        #[cfg(unix)]
        {
            let fw = v1_app.join("Contents/Frameworks/Kit.framework");
            assert_eq!(
                std::fs::read_link(fw.join("Versions/Current")).unwrap(),
                Path::new("A")
            );
            assert_eq!(
                std::fs::read_link(fw.join("Kit")).unwrap(),
                Path::new("Versions/Current/Kit")
            );
            assert_eq!(std::fs::read(fw.join("Kit")).unwrap(), b"framework");
        }
        assert_eq!(res.bundle_path, v1_app);
        assert_eq!(res.detected_version.as_deref(), Some("2.4.1"));
        assert!(!v1_app.join("Contents").join("old").exists());
        assert_eq!(
            std::fs::read(v1_app.join("Contents").join("MacOS").join("Foo")).unwrap(),
            b"bin-v2"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn copied_dmg_layout_checks_framework_before_release_publication() {
        use std::{
            fs,
            os::unix::fs::{symlink, PermissionsExt},
        };
        let scratch = yezi_net::test_support::private_tempdir();
        let apps = scratch.path().join("Applications");
        fs::create_dir(&apps).unwrap();
        let app = std::ffi::OsStr::new("CopiedKit.app");
        let sibling = apps.join("neighbor");
        fs::write(&sibling, b"keep").unwrap();
        let stage = |variant: &'static str| {
            move |_src, dst: PathBuf| async move {
                let fw = dst.join("Contents/Frameworks/Kit.framework");
                let binary = fw.join("Versions/A/Kit");
                fs::create_dir_all(binary.parent().unwrap()).unwrap();
                fs::write(&binary, b"ordinary staged framework").unwrap();
                fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
                symlink("Versions/Current/Kit", fw.join("Kit")).unwrap();
                symlink(variant, fw.join("Versions/Current")).unwrap();
                Ok(())
            }
        };
        // Substitute only the finished ditto tree; use the real publication
        // path. An omitted resource and a regular file where the copied link
        // promises a directory must both fail without publishing anything.
        for target in ["Omitted", "A/Kit/", "A/Kit/."] {
            let bad = super::stage_and_swap_app_bundle(
                Path::new("fixture"),
                &apps,
                app,
                super::Placement::default(),
                stage(target),
            )
            .await
            .unwrap_err();
            assert!(bad.contains("链接"), "{target}: {bad}");
            assert!(!apps.join(app).exists());
            assert_eq!(fs::read(&sibling).unwrap(), b"keep");
        }
        let (installed, _, _) = super::stage_and_swap_app_bundle(
            Path::new("fixture"),
            &apps,
            app,
            super::Placement::default(),
            stage("A/."),
        )
        .await
        .unwrap();
        let fw = installed.join("Contents/Frameworks/Kit.framework");
        assert_eq!(
            fs::read_link(fw.join("Kit")).unwrap(),
            Path::new("Versions/Current/Kit")
        );
        assert_eq!(
            fs::read_link(fw.join("Versions/Current"))
                .unwrap()
                .as_os_str(),
            "A/."
        );
        assert_eq!(
            fs::read(fw.join("Kit")).unwrap(),
            b"ordinary staged framework"
        );
        assert_eq!(
            fs::metadata(fw.join("Kit")).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(fs::read(sibling).unwrap(), b"keep");
    }

    #[test]
    fn dmg_mount_guard_detaches_on_early_drop_with_expected_argv() {
        use std::sync::{Arc, Mutex};
        let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&calls);
        {
            let _guard = super::DmgMountGuard::with_detach_hook(
                std::path::PathBuf::from("/Volumes/TestApp"),
                Arc::new(move |argv| recorded.lock().unwrap().push(argv)),
            );
        }
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0],
            vec!["hdiutil", "detach", "/Volumes/TestApp", "-force"]
        );
    }

    #[tokio::test]
    async fn dmg_mount_guard_detach_disarms_drop_without_double_detach() {
        use std::sync::{Arc, Mutex};
        let calls: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&calls);
        let guard = super::DmgMountGuard::with_detach_hook(
            std::path::PathBuf::from("/Volumes/TestApp"),
            Arc::new(move |argv| recorded.lock().unwrap().push(argv)),
        );
        guard.detach().await;
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "显式 detach 后 Drop 不得重复卸载");
    }

    #[tokio::test]
    async fn dmg_upgrade_copy_failure_preserves_existing_v1_bundle() {
        let apps = yezi_net::test_support::private_tempdir();
        let src = tempfile::tempdir().unwrap();
        let src_app = src.path().join("MyApp.app");
        std::fs::create_dir_all(&src_app).unwrap();

        let dest_app = apps.path().join("MyApp.app");
        std::fs::create_dir_all(dest_app.join("Contents")).unwrap();
        std::fs::write(dest_app.join("Contents").join("version"), b"v1.0.0").unwrap();

        let err = super::stage_and_swap_app_bundle(
            &src_app,
            apps.path(),
            std::ffi::OsStr::new("MyApp.app"),
            super::Placement::default(),
            |_src, dst| async move {
                std::fs::create_dir_all(&dst).unwrap();
                std::fs::write(dst.join("partial"), b"half").unwrap();
                Err("cp failed: disk full".to_string())
            },
        )
        .await
        .expect_err("copy failure must abort upgrade");

        assert!(err.contains("disk full"), "{err}");
        assert_eq!(
            std::fs::read(dest_app.join("Contents").join("version")).unwrap(),
            b"v1.0.0"
        );
        let entries: Vec<_> = std::fs::read_dir(apps.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("MyApp.app")]);
    }

    #[tokio::test]
    async fn dmg_copy_cannot_replace_an_unbound_application() {
        let apps = yezi_net::test_support::private_tempdir();
        let src = tempfile::tempdir().unwrap();
        let src_app = src.path().join("MyApp.app");
        std::fs::create_dir_all(&src_app).unwrap();

        let dest_app = apps.path().join("MyApp.app");
        std::fs::create_dir_all(dest_app.join("Contents")).unwrap();
        std::fs::write(dest_app.join("Contents").join("version"), b"v1.0.0").unwrap();
        std::fs::write(dest_app.join("Contents").join("old_only"), b"old").unwrap();

        super::stage_and_swap_app_bundle(
            &src_app,
            apps.path(),
            std::ffi::OsStr::new("MyApp.app"),
            super::Placement::default(),
            |_src, dst| async move {
                std::fs::create_dir_all(dst.join("Contents")).unwrap();
                std::fs::write(dst.join("Contents").join("version"), b"v2.0.0").unwrap();
                Ok(())
            },
        )
        .await
        .expect_err("unbound old application must remain");

        assert_eq!(
            std::fs::read(dest_app.join("Contents").join("version")).unwrap(),
            b"v1.0.0"
        );
        assert_eq!(
            std::fs::read(dest_app.join("Contents/old_only")).unwrap(),
            b"old"
        );
        let entries: Vec<_> = std::fs::read_dir(apps.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("MyApp.app")]);
    }

    #[test]
    fn dmg_swap_failure_restores_v1_from_backup() {
        let apps = yezi_net::test_support::private_tempdir();
        let dest_app = apps.path().join("MyApp.app");
        let staging_app = apps.path().join(".MyApp.app.yezi-stage-test");
        std::fs::create_dir_all(&dest_app).unwrap();
        std::fs::write(dest_app.join("version"), b"v1").unwrap();
        std::fs::create_dir_all(&staging_app).unwrap();
        std::fs::write(staging_app.join("version"), b"v2").unwrap();

        let mut step = 0usize;
        let err = crate::installer::portable::atomic_swap_dir_with(
            &staging_app,
            &dest_app,
            |from, to| {
                step += 1;
                if step == 2 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "injected swap failure",
                    ));
                }
                std::fs::rename(from, to)
            },
        )
        .expect_err("injected swap error must fail");

        assert!(err.contains("已恢复旧版本"), "{err}");
        assert_eq!(std::fs::read(dest_app.join("version")).unwrap(), b"v1");
    }
}
