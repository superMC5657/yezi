#![cfg(any(target_os = "macos", test))]

#[cfg(target_os = "macos")]
use super::InstallOutcome;
use crate::installer::inplace::preflight_parent_writable;
use crate::installer::portable::{unpack_archive_to_staging, StagingDirGuard};
use crate::installer::AssetKind;
use std::path::{Path, PathBuf};

/// macOS `.app` 安装/更新结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledBundleResult {
    pub bundle_path: PathBuf,
    pub detected_version: Option<String>,
}

/// 选择 macOS 首次安装应用目录：`/Applications` 可写优先，否则自动降级并创建 `~/Applications`。
pub fn choose_fresh_macos_apps_dir(sys_apps: &Path, user_apps: &Path) -> PathBuf {
    if preflight_parent_writable(sys_apps).is_ok() {
        return sys_apps.to_path_buf();
    }
    let _ = std::fs::create_dir_all(user_apps);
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
        "open".to_string(),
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
    let plist = bundle_path.join("Contents").join("Info.plist");
    #[cfg(target_os = "macos")]
    {
        if let Some(meta) = crate::scanner::macos::read_info_plist(&plist) {
            return meta.version_string().map(str::to_string);
        }
    }
    let bytes = std::fs::read(&plist).ok()?;
    let xml = String::from_utf8_lossy(&bytes);
    crate::scanner::macos::parse_info_plist_xml(&xml)
        .and_then(|m| m.version_string().map(str::to_string))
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

static MACOS_STAGE_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn sibling_bundle_path(apps_dir: &Path, app_name: &std::ffi::OsStr, tag: &str) -> PathBuf {
    let nonce = MACOS_STAGE_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    apps_dir.join(format!(
        ".{}.yezi-{}-{}-{}",
        app_name.to_string_lossy(),
        tag,
        std::process::id(),
        nonce
    ))
}

fn swap_staged_bundle_with<F>(
    staging_app: &Path,
    dest_app: &Path,
    apps_dir: &Path,
    app_name: &std::ffi::OsStr,
    mut rename_fn: F,
) -> Result<(), String>
where
    F: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    if !dest_app.exists() {
        rename_fn(staging_app, dest_app)
            .map_err(|e| format!("提交应用至 {} 失败: {}", dest_app.display(), e))?;
        return Ok(());
    }

    let backup_app = sibling_bundle_path(apps_dir, app_name, "bak");
    rename_fn(dest_app, &backup_app).map_err(|e| {
        format!(
            "无法备份已存在的旧版本 {}（权限不足或应用正在运行）: {}。已中止安装，避免损坏旧版本",
            dest_app.display(),
            e
        )
    })?;

    if let Err(swap_err) = rename_fn(staging_app, dest_app) {
        return match rename_fn(&backup_app, dest_app) {
            Ok(()) => Err(format!(
                "替换新版本 {} 失败，已恢复旧版本: {}",
                dest_app.display(),
                swap_err
            )),
            Err(restore_err) => Err(format!(
                "替换新版本 {} 失败 ({})，且恢复旧版本失败 ({})；旧版本备份保留在 {}",
                dest_app.display(),
                swap_err,
                restore_err,
                backup_app.display()
            )),
        };
    }

    let _ = std::fs::remove_dir_all(&backup_app);
    Ok(())
}

async fn stage_and_swap_app_bundle<F, Fut>(
    src_app: &Path,
    apps_dir: &Path,
    app_name: &std::ffi::OsStr,
    copy_fn: F,
) -> Result<(), String>
where
    F: FnOnce(PathBuf, PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let staging_app = sibling_bundle_path(apps_dir, app_name, "stage");
    let dest_app = apps_dir.join(app_name);

    if let Err(copy_err) = copy_fn(src_app.to_path_buf(), staging_app.clone()).await {
        let cleanup_path = staging_app.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if cleanup_path.exists() {
                let _ = std::fs::remove_dir_all(&cleanup_path);
            }
        })
        .await;
        return Err(copy_err);
    }

    let apps_dir_owned = apps_dir.to_path_buf();
    let app_name_owned = app_name.to_os_string();
    let staging_for_swap = staging_app.clone();
    tokio::task::spawn_blocking(move || {
        let res = swap_staged_bundle_with(
            &staging_for_swap,
            &dest_app,
            &apps_dir_owned,
            &app_name_owned,
            |from, to| std::fs::rename(from, to),
        );
        if res.is_err() && staging_for_swap.exists() {
            let _ = std::fs::remove_dir_all(&staging_for_swap);
        }
        res
    })
    .await
    .map_err(|e| format!("原子替换应用线程异常: {}", e))?
}

fn copy_dir_recursive_sync(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|e| format!("创建暂存应用目录失败 ({}): {}", dst.display(), e))?;
    let entries = std::fs::read_dir(src)
        .map_err(|e| format!("读取应用包目录失败 ({}): {}", src.display(), e))?;
    for entry in entries.flatten() {
        let s = entry.path();
        let d = dst.join(entry.file_name());
        let Ok(meta) = std::fs::symlink_metadata(&s) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copy_dir_recursive_sync(&s, &d)?;
        } else if meta.is_file() {
            std::fs::copy(&s, &d).map_err(|e| {
                format!(
                    "复制应用文件失败 ({} -> {}): {}",
                    s.display(),
                    d.display(),
                    e
                )
            })?;
            #[cfg(unix)]
            {
                let _ = std::fs::set_permissions(&d, meta.permissions());
            }
        }
    }
    Ok(())
}

fn cleanup_renamed_old_bundle(dest_bundle: &Path, existing_bundle: Option<&Path>) {
    let Some(old) = existing_bundle else {
        return;
    };
    if old != dest_bundle
        && old.parent() == dest_bundle.parent()
        && old
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
        && old.is_dir()
    {
        let _ = std::fs::remove_dir_all(old);
    }
}

/// 从 `.app.zip` / `.app.tar.*` 解包并原子安装/替换 `.app` 包到指定父目录（跨平台可单测）。
pub async fn install_app_archive_into(
    archive_path: &Path,
    archive_kind: &AssetKind,
    target_parent_dir: &Path,
    existing_bundle: Option<&Path>,
) -> Result<InstalledBundleResult, String> {
    let nonce = MACOS_STAGE_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let unpack_dir =
        std::env::temp_dir().join(format!("yezi-mac-archive-{}-{}", std::process::id(), nonce));
    let unpack_guard = StagingDirGuard::new(unpack_dir);
    let archive_owned = archive_path.to_path_buf();
    let kind_owned = archive_kind.clone();
    let unpack_path = unpack_guard.path().to_path_buf();

    let (promote_dir, _) = tokio::task::spawn_blocking(move || {
        unpack_archive_to_staging(&archive_owned, &kind_owned, &unpack_path)
    })
    .await
    .map_err(|e| e.to_string())??;

    let Some(src_app) = find_app_bundle(&promote_dir) else {
        return Err("归档内未发现有效的 .app 应用程序包".to_string());
    };
    let app_name = src_app
        .file_name()
        .ok_or_else(|| "无法获取 .app 目录名称".to_string())?
        .to_os_string();

    std::fs::create_dir_all(target_parent_dir).map_err(|e| {
        format!(
            "创建 macOS 应用目录失败 ({}): {}",
            target_parent_dir.display(),
            e
        )
    })?;
    preflight_parent_writable(target_parent_dir)?;

    stage_and_swap_app_bundle(
        &src_app,
        target_parent_dir,
        &app_name,
        |src, dst| async move {
            tokio::task::spawn_blocking(move || copy_dir_recursive_sync(&src, &dst))
                .await
                .map_err(|e| e.to_string())?
        },
    )
    .await?;

    let dest_bundle = target_parent_dir.join(&app_name);
    cleanup_renamed_old_bundle(&dest_bundle, existing_bundle);
    let detected_version = read_macos_bundle_version(&dest_bundle);

    Ok(InstalledBundleResult {
        bundle_path: dest_bundle,
        detected_version,
    })
}

/// macOS DMG 安装体（新装优先 `/Applications`，无权自动降级 `~/Applications`）。
#[cfg(target_os = "macos")]
pub async fn install_dmg(installer_path: &Path) -> Result<InstallOutcome, String> {
    let res = install_dmg_into(installer_path, None, None).await?;
    Ok(InstallOutcome::Installed(format!(
        "已成功解包并安装至 {}",
        res.bundle_path.display()
    )))
}

/// macOS DMG 目标感知安装/原地替换。
#[cfg(target_os = "macos")]
pub async fn install_dmg_into(
    installer_path: &Path,
    target_parent_dir: Option<&Path>,
    existing_bundle: Option<&Path>,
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

    let Some(target_app) = find_app_bundle(mount.volume()) else {
        mount.detach().await;
        return Err("DMG 挂载卷内未发现有效 .app 应用程序包".to_string());
    };

    let app_name = target_app
        .file_name()
        .ok_or_else(|| "无法获取 .app 目录名称".to_string())?
        .to_os_string();

    let dest_parent = match target_parent_dir {
        Some(dir) => {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("创建目标应用目录失败 ({}): {}", dir.display(), e))?;
            dir.to_path_buf()
        }
        None => default_fresh_macos_apps_dir(),
    };
    preflight_parent_writable(&dest_parent)?;

    let app_name_for_err = app_name.to_string_lossy().to_string();
    let dest_parent_for_err = dest_parent.display().to_string();
    let install_res = stage_and_swap_app_bundle(
        &target_app,
        &dest_parent,
        &app_name,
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
    install_res?;

    let dest_bundle = dest_parent.join(&app_name);
    cleanup_renamed_old_bundle(&dest_bundle, existing_bundle);
    let detected_version = read_macos_bundle_version(&dest_bundle);

    Ok(InstalledBundleResult {
        bundle_path: dest_bundle,
        detected_version,
    })
}

/// macOS PKG 安装体。
#[cfg(target_os = "macos")]
pub async fn install_pkg(installer_path: &Path) -> Result<InstallOutcome, String> {
    let argv = pkg_open_argv(installer_path);
    let status = super::run_argv(&argv)
        .await
        .map_err(|e| format!("拉起 macOS PKG 安装器失败: {}", e))?;

    if status.success() {
        Ok(InstallOutcome::Installed(
            "macOS PKG 安装已完成".to_string(),
        ))
    } else {
        Err("macOS PKG 安装向导未完成或被取消".to_string())
    }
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
        let dir = tempfile::tempdir().unwrap();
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

    #[tokio::test]
    async fn install_app_archive_into_swaps_existing_bundle_and_reads_plist_version() {
        let dir = tempfile::tempdir().unwrap();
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
            zw.finish().unwrap();
        }

        let res = install_app_archive_into(
            &archive_path,
            &AssetKind::PortableZip,
            &user_apps,
            Some(&v1_app),
        )
        .await
        .unwrap();

        assert_eq!(res.bundle_path, v1_app);
        assert_eq!(res.detected_version.as_deref(), Some("2.4.1"));
        assert!(!v1_app.join("Contents").join("old").exists());
        assert_eq!(
            std::fs::read(v1_app.join("Contents").join("MacOS").join("Foo")).unwrap(),
            b"bin-v2"
        );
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
        let apps = tempfile::tempdir().unwrap();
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
    async fn dmg_upgrade_success_atomically_replaces_v1_without_leftover_dirs() {
        let apps = tempfile::tempdir().unwrap();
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
            |_src, dst| async move {
                std::fs::create_dir_all(dst.join("Contents")).unwrap();
                std::fs::write(dst.join("Contents").join("version"), b"v2.0.0").unwrap();
                Ok(())
            },
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read(dest_app.join("Contents").join("version")).unwrap(),
            b"v2.0.0"
        );
        assert!(!dest_app.join("Contents").join("old_only").exists());
        let entries: Vec<_> = std::fs::read_dir(apps.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("MyApp.app")]);
    }

    #[test]
    fn dmg_swap_failure_restores_v1_from_backup() {
        let apps = tempfile::tempdir().unwrap();
        let dest_app = apps.path().join("MyApp.app");
        let staging_app = apps.path().join(".MyApp.app.yezi-stage-test");
        std::fs::create_dir_all(&dest_app).unwrap();
        std::fs::write(dest_app.join("version"), b"v1").unwrap();
        std::fs::create_dir_all(&staging_app).unwrap();
        std::fs::write(staging_app.join("version"), b"v2").unwrap();

        let mut step = 0usize;
        let err = super::swap_staged_bundle_with(
            &staging_app,
            &dest_app,
            apps.path(),
            std::ffi::OsStr::new("MyApp.app"),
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
