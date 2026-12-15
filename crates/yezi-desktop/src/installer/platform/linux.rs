#![cfg(any(target_os = "linux", test))]

use super::InstallOutcome;
use std::path::Path;

/// Linux 提权安装 argv 纯函数（供单测直调锁定真实实现）。
pub fn deb_install_argv(path: &Path) -> Vec<String> {
    vec![
        "/usr/bin/pkexec".to_string(),
        "/usr/bin/dpkg".to_string(),
        "--root=/".to_string(),
        "--admindir=/var/lib/dpkg".to_string(),
        "-i".to_string(),
        "--".to_string(),
        path.to_string_lossy().to_string(),
    ]
}

/// Linux rpm 提权安装/升级 argv 纯函数（使用 `-U` 同时支持首次安装与原地升级）。
pub fn rpm_install_argv(path: &Path) -> Vec<String> {
    vec![
        "pkexec".to_string(),
        "rpm".to_string(),
        "-U".to_string(),
        path.to_string_lossy().to_string(),
    ]
}

/// `dpkg -L <pkg>` 查询 argv 纯函数。
pub fn dpkg_list_argv(pkg: &str) -> Vec<String> {
    vec![
        "/usr/bin/dpkg-query".to_string(),
        "-L".to_string(),
        "--".to_string(),
        pkg.trim().to_string(),
    ]
}

/// `rpm -ql <pkg>` 查询 argv 纯函数。
pub fn rpm_list_argv(pkg: &str) -> Vec<String> {
    vec![
        "/usr/bin/rpm".to_string(),
        "-ql".to_string(),
        "--".to_string(),
        pkg.trim().to_string(),
    ]
}

/// `dpkg-query -W -f=${Version} <pkg>` 版本查询 argv 纯函数。
pub fn dpkg_query_version_argv(pkg: &str) -> Vec<String> {
    vec![
        "/usr/bin/dpkg-query".to_string(),
        "-W".to_string(),
        "-f=${Version}".to_string(),
        "--".to_string(),
        pkg.trim().to_string(),
    ]
}

/// `rpm -q --qf %{VERSION} <pkg>` 版本查询 argv 纯函数。
pub fn rpm_query_version_argv(pkg: &str) -> Vec<String> {
    vec![
        "/usr/bin/rpm".to_string(),
        "-q".to_string(),
        "--qf".to_string(),
        "%{VERSION}".to_string(),
        "--".to_string(),
        pkg.trim().to_string(),
    ]
}

fn resolve_via_pkg_manager(
    package_names: &[String],
    candidates: &[String],
    list_argv: fn(&str) -> Vec<String>,
) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        for pkg in package_names {
            let p = pkg.trim();
            if p.is_empty() {
                continue;
            }
            let argv = list_argv(p);
            let (prog, args) = argv.split_first()?;
            let Some(text) = super::super::deb::package_query(
                prog,
                &args.iter().map(String::as_str).collect::<Vec<_>>(),
            ) else {
                continue;
            };
            if let Some(found) =
                yezi_scanner::AppScanner::pick_and_canonicalize_package_path(&text, candidates)
            {
                return Some(found);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (package_names, candidates, list_argv);
        None
    }
}

pub fn resolve_deb_installed_path(
    package_names: &[String],
    candidates: &[String],
) -> Option<String> {
    resolve_via_pkg_manager(package_names, candidates, dpkg_list_argv)
}

pub fn resolve_rpm_installed_path(
    package_names: &[String],
    candidates: &[String],
) -> Option<String> {
    resolve_via_pkg_manager(package_names, candidates, rpm_list_argv)
}

fn query_pkg_version(
    package_names: &[String],
    ver_argv: fn(&str) -> Vec<String>,
) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        for pkg in package_names {
            let p = pkg.trim();
            if p.is_empty() {
                continue;
            }
            let argv = ver_argv(p);
            let (prog, args) = argv.split_first()?;
            let Some(output) = super::super::deb::package_query(
                prog,
                &args.iter().map(String::as_str).collect::<Vec<_>>(),
            ) else {
                continue;
            };
            let ver = output.trim().to_string();
            if !ver.is_empty() {
                return Some(ver);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (package_names, ver_argv);
        None
    }
}

pub fn resolve_deb_installed_version(package_names: &[String]) -> Option<String> {
    query_pkg_version(package_names, dpkg_query_version_argv)
}

pub fn resolve_rpm_installed_version(package_names: &[String]) -> Option<String> {
    query_pkg_version(package_names, rpm_query_version_argv)
}

/// 按落盘路径反查所属系统包类型（`deb` / `rpm`）与清理后的静态版本。
pub fn resolve_package_owner_by_path(
    install_path: &str,
) -> Option<(crate::installer::AssetKind, Option<String>)> {
    #[cfg(target_os = "linux")]
    {
        let clean = install_path.trim().trim_matches('"');
        if clean.is_empty() {
            return None;
        }
        if let Some(search) =
            super::super::deb::package_query("/usr/bin/dpkg-query", &["-S", "--", clean])
        {
            let owners = yezi_scanner::linux::parse_dpkg_search_output(&search);
            if let Some(pkg) = owners.get(clean) {
                let ver = resolve_deb_installed_version(std::slice::from_ref(pkg))
                    .map(|v| yezi_scanner::linux::clean_distro_package_version(&v));
                return Some((crate::installer::AssetKind::Deb, ver));
            }
        }
        if let Some(output) = super::super::deb::package_query(
            "/usr/bin/rpm",
            &["-qf", "--qf", "%{VERSION}\n", "--", clean],
        ) {
            let ver = output
                .lines()
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.contains(' '))
                .map(yezi_scanner::linux::clean_distro_package_version);
            return Some((crate::installer::AssetKind::Rpm, ver));
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = install_path;
        None
    }
}

/// AppImage 赋权 argv 纯函数。
pub fn appimage_chmod_argv(path: &Path) -> Vec<String> {
    vec![
        "chmod".to_string(),
        "+x".to_string(),
        path.to_string_lossy().to_string(),
    ]
}

/// AppImage 启动 argv 纯函数（单元素：路径本身）。
pub fn appimage_launch_argv(path: &Path) -> Vec<String> {
    vec![path.to_string_lossy().to_string()]
}

/// Linux AppImage 托管安装与原地原子替换（绝不在安装/更新过程中阻塞运行 AppImage）。
pub fn install_appimage_into(
    downloaded_path: &Path,
    target_file: &Path,
    is_upgrade: bool,
) -> Result<InstallOutcome, String> {
    if !downloaded_path.is_file() {
        return Err(format!(
            "AppImage 文件不存在: {}",
            downloaded_path.display()
        ));
    }
    if !is_upgrade {
        if let Some(parent) = target_file.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建 AppImage 安装目录失败 ({}): {}", parent.display(), e))?;
        }
    }
    let final_path = crate::installer::inplace::atomic_swap_file(downloaded_path, target_file)?;
    Ok(InstallOutcome::Installed(format!(
        "AppImage 已落盘至: {}",
        final_path.display()
    )))
}

#[cfg(target_os = "linux")]
async fn run_pkexec_package_installer(
    argv: &[String],
    tool_label: &str,
    pkg_kind: &str,
) -> crate::AppResult<InstallOutcome> {
    let status = if tool_label == "dpkg" {
        let argv = argv.to_vec();
        super::super::run_blocking(move || super::super::deb::install_status(&argv)).await?
    } else {
        super::run_argv(argv).await
    }
    .map_err(|e| crate::AppError::new(format!("调起 pkexec {} 失败: {}", tool_label, e)))?;
    if status.success() {
        Ok(InstallOutcome::Installed(format!(
            "{} 包安装已完成",
            pkg_kind
        )))
    } else {
        Err(crate::AppError::cancelled(format!(
            "{} 包提权安装未完成或被取消",
            pkg_kind
        )))
    }
}

#[cfg(target_os = "linux")]
pub async fn install_deb(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    let argv = deb_install_argv(installer_path);
    run_pkexec_package_installer(&argv, "dpkg", "deb").await
}

#[cfg(target_os = "linux")]
pub async fn install_rpm(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    let argv = rpm_install_argv(installer_path);
    run_pkexec_package_installer(&argv, "rpm", "rpm").await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpm_uses_upgrade_flag_and_query_argvs_match() {
        assert_eq!(
            rpm_install_argv(Path::new("/tmp/app.rpm")),
            vec!["pkexec", "rpm", "-U", "/tmp/app.rpm"]
        );
        assert_eq!(
            dpkg_query_version_argv("obsidian"),
            vec![
                "/usr/bin/dpkg-query",
                "-W",
                "-f=${Version}",
                "--",
                "obsidian"
            ]
        );
        assert_eq!(
            rpm_query_version_argv("obsidian"),
            vec!["/usr/bin/rpm", "-q", "--qf", "%{VERSION}", "--", "obsidian"]
        );
    }

    #[test]
    fn install_appimage_into_places_managed_and_updates_exact_path_without_spawning() {
        let dir = tempfile::tempdir().unwrap();
        let src_dl = dir.path().join("Downloads").join("Obsidian-1.7.0.AppImage");
        std::fs::create_dir_all(src_dl.parent().unwrap()).unwrap();
        std::fs::write(&src_dl, b"appimage-v1-not-an-elf").unwrap();

        let managed = dir
            .path()
            .join("yezi-apps")
            .join("obsidian-obsidian")
            .join("Obsidian.AppImage");
        let res = install_appimage_into(&src_dl, &managed, false).unwrap();
        assert!(matches!(res, InstallOutcome::Installed(_)));
        assert_eq!(std::fs::read(&managed).unwrap(), b"appimage-v1-not-an-elf");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&managed).unwrap().permissions().mode();
            assert_ne!(mode & 0o111, 0);
        }

        // 原地更新用户自定义的 ~/Applications/Obsidian-1.7.0.AppImage：保留精确路径与文件名
        let custom = dir.path().join("UserApps").join("Obsidian-1.7.0.AppImage");
        std::fs::create_dir_all(custom.parent().unwrap()).unwrap();
        std::fs::write(&custom, b"old-appimage").unwrap();

        let v2_dl = dir.path().join("Downloads").join("Obsidian-1.8.0.AppImage");
        std::fs::write(&v2_dl, b"new-appimage-v2").unwrap();
        install_appimage_into(&v2_dl, &custom, true).unwrap();
        assert_eq!(std::fs::read(&custom).unwrap(), b"new-appimage-v2");
    }
}
