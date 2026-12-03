use super::resolve_uninstaller_command;
use crate::models::InstalledApp;
use crate::{AppResult, AppState};
use tauri::State;

/// 归一化并校验入站 `app_id`。
pub(crate) fn resolve_managed_app_id(raw: &str) -> Result<String, String> {
    super::require_app_id(raw)
}

/// 判断安装方式是否为便携版（`.zip`、`.tar.*` 与单文件便携二进制统一走便携清理路径）。
pub(crate) fn is_portable_install_method(method: &str) -> bool {
    matches!(
        method,
        "portable_zip" | "portable_tarball" | "portable_binary"
    )
}

/// 枚举当前应用可能拥有的便携隔离目录（自定义 `portable_dir` 优先，兼顾默认目录）。
pub(crate) fn resolve_owned_portable_dirs(
    app_id: &str,
    custom_portable_dir: Option<&str>,
) -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = custom_portable_dir {
        let trimmed = base.trim();
        if !trimmed.is_empty() {
            dirs.push(crate::installer::dirs_or_fallback_with_base(
                app_id,
                Some(trimmed),
            ));
        }
    }
    let default_dir = crate::installer::dirs_or_fallback(app_id);
    if !dirs.contains(&default_dir) {
        dirs.push(default_dir);
    }
    dirs
}

/// 校验候选目录是否位于 YeZi 自建的隔离便携目录内（规范化后逐级路径比较）。
pub(crate) fn is_owned_portable_dir(
    candidate: &std::path::Path,
    owned_dir: &std::path::Path,
) -> bool {
    let Ok(canon_candidate) = std::fs::canonicalize(candidate) else {
        return false;
    };
    let Ok(canon_owned) = std::fs::canonicalize(owned_dir) else {
        return false;
    };
    if canon_candidate.starts_with(&canon_owned) {
        return true;
    }
    // 针对 Windows 平台不区分大小写且兼顾路径分隔符的前缀比对回退方案。
    // 用 `cfg!` 而非 `#[cfg]` 块做尾表达式，避免 `needless_return` 与块值丢弃冲突。
    if cfg!(target_os = "windows") {
        let cand = canon_candidate.to_string_lossy().to_lowercase();
        let mut owned = canon_owned.to_string_lossy().to_lowercase();
        while owned.ends_with('\\') || owned.ends_with('/') {
            owned.pop();
        }
        if cand == owned {
            return true;
        }
        cand.starts_with(&owned) && cand[owned.len()..].starts_with(['\\', '/'])
    } else {
        false
    }
}

/// 校验待删除的自有便携隔离目录确为真实目录（非符号链接）且规范化后仍严格落于其父根目录内。
fn is_safe_owned_dir_for_removal(owned_dir: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(owned_dir) else {
        return false;
    };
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

/// 清理便携应用路径（多自有目录口径）：命中任一自有隔离目录时整目录删除（避免子目录残留），
/// 共享目录仅删除对应文件；失败返回 Err 以保留记录。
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
            } else if install_path.is_file() && install_path.exists() {
                std::fs::remove_file(install_path).map_err(|e| {
                    format!("删除清单记录文件失败 ({}): {}", install_path.display(), e)
                })?;
            }
        }
    }
    Ok(())
}

/// 清理便携应用路径：自有隔离目录整目录删除，共享目录仅删除对应文件；失败返回 Err 以保留记录。
#[cfg(test)]
pub(crate) fn cleanup_portable_path(
    install_path: &std::path::Path,
    owned_dir: &std::path::Path,
) -> Result<(), String> {
    cleanup_portable_path_in(install_path, &[owned_dir.to_path_buf()])
}

/// 解析并校验位于 Desktop 目录内的快捷方式路径，防止路径穿越误删外部文件。
#[cfg(target_os = "windows")]
fn deletable_desktop_lnk(desktop: &std::path::Path, app_name: &str) -> Option<std::path::PathBuf> {
    if app_name.trim().is_empty() {
        return None;
    }
    let name = crate::installer::sanitize_shortcut_name(app_name);
    let lnk = desktop.join(format!("{}.lnk", name));
    if !lnk.is_file() {
        return None;
    }
    let canon_lnk = lnk.canonicalize().ok()?;
    let canon_desktop = desktop.canonicalize().ok()?;
    (canon_lnk.starts_with(&canon_desktop) && canon_lnk.parent() == Some(canon_desktop.as_path()))
        .then_some(lnk)
}

/// 在指定桌面目录内清理应用名与规范 id 对应的快捷方式（去重，兼顾新旧便携命名）。
#[cfg(target_os = "windows")]
fn cleanup_desktop_shortcuts_in(desktop: &std::path::Path, app_name: &str, app_id: &str) {
    let mut seen: Vec<String> = Vec::new();
    for raw in [app_name, app_id] {
        if raw.trim().is_empty() {
            continue;
        }
        let key = crate::installer::sanitize_shortcut_name(raw).to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        if let Some(lnk) = deletable_desktop_lnk(desktop, raw) {
            if let Err(e) = std::fs::remove_file(&lnk) {
                let mut ev = crate::z_log::WideEvent::new("installer", "shortcut cleanup failed");
                ev.field("reason", crate::log_support::short_reason(&e.to_string()))
                    .dev(
                        "file",
                        crate::log_support::file_base(&lnk.to_string_lossy()),
                    );
                ev.warn();
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn cleanup_desktop_shortcuts(app_name: &str, app_id: &str) {
    let desktop = crate::installer::paths::user_desktop_dir();
    cleanup_desktop_shortcuts_in(&desktop, app_name, app_id);
}

/// 定位并运行应用的官方卸载程序；找不到时报错并提示「从列表移除」，从不自行删除安装目录。
async fn run_official_uninstaller(app: &InstalledApp) -> Result<(), String> {
    let resolved_uninst = {
        let (name, id, path, cmd) = (
            app.app_name.clone(),
            app.app_id.clone(),
            app.install_path.clone(),
            app.uninstall_command.clone(),
        );
        crate::installer::run_blocking(move || {
            resolve_uninstaller_command(&name, &id, &path, cmd.as_deref())
        })
        .await
        .map_err(|e| e.to_string())?
    };

    if let Some(cmd_str) = resolved_uninst {
        crate::installer::executor::execute_uninstallation(
            &cmd_str,
            &app.install_path,
            &app.app_name,
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    } else {
        Err(format!(
            "未在系统中检测到 {} 的官方卸载程序。如需从 YeZi 中移除管理记录，请在卡片更多操作中选择「从列表移除」",
            app.app_name
        ))
    }
}

#[tauri::command(rename_all = "camelCase")]
pub async fn uninstall_app(state: State<'_, AppState>, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    let started = std::time::Instant::now();
    let trace = crate::z_log::new_trace_id();
    let mut start_ev = crate::z_log::WideEvent::new("installer", "uninstall start");
    start_ev.field("id", &app_id).field("t", &trace);
    start_ev.info();

    let res = uninstall_app_inner(&state, &app_id).await;
    match &res {
        Ok((_, method)) => {
            let mut ev =
                crate::z_log::WideEvent::new("installer", "uninstall done").with_started(started);
            ev.field("id", &app_id)
                .field("t", &trace)
                .dev("method", method);
            ev.info();
        }
        Err(e) => {
            let mut ev =
                crate::z_log::WideEvent::new("installer", "uninstall failed").with_started(started);
            ev.field("id", &app_id)
                .field("reason", crate::log_support::short_reason(&e.to_string()))
                .field("t", &trace);
            ev.error();
        }
    }
    res.map(|(hit, _)| hit)
}

/// 卸载主流程；返回（是否命中纳管记录, 安装方式）。
async fn uninstall_app_inner(state: &AppState, app_id: &str) -> AppResult<(bool, String)> {
    let app_id = app_id.to_string();
    let (installed_app, custom_portable_dir) = {
        let db = state.db()?;
        let installed = db.get_installed_app(&app_id).map_err(|e| e.to_string())?;
        let portable_dir = db.get_setting("portable_dir").ok().flatten().and_then(|s| {
            let t = s.trim().to_string();
            (!t.is_empty()).then_some(t)
        });
        (installed, portable_dir)
    };

    let app = match installed_app {
        Some(a) => a,
        None => {
            let cat = state
                .catalog
                .get_catalog_item(&app_id)
                .ok_or_else(|| format!("未找到 ID 为 {} 的应用安装记录", app_id))?;
            let resolved_path = {
                let (name, id, repo) = (cat.name.clone(), cat.id.clone(), cat.repo.clone());
                crate::installer::run_blocking(move || {
                    crate::scanner::AppScanner::resolve_installed_app_path(&name, &id, Some(&repo))
                })
                .await?
            };
            InstalledApp {
                app_id: cat.id.clone(),
                app_name: cat.name.clone(),
                version: cat.default_version.clone(),
                version_source: crate::models::VersionSource::Auto,
                installed_at: 0,
                install_method: "system_import".to_string(),
                install_path: resolved_path.unwrap_or_default(),
                asset_name: "system_detected".to_string(),
                asset_sha256: "system_verified".to_string(),
                uninstall_command: None,
                icon: Some(cat.icon),
                icon_bg: Some(cat.icon_bg),
            }
        }
    };

    let owned_portable_dirs =
        resolve_owned_portable_dirs(&app.app_id, custom_portable_dir.as_deref());

    // 便携版清理（zip 与 tarball 统一处理）：仅在自有隔离目录内整目录删除，失败则中止以保留记录。
    if is_portable_install_method(&app.install_method) {
        let path = std::path::PathBuf::from(&app.install_path);
        let owned = owned_portable_dirs.clone();
        crate::installer::run_blocking(move || cleanup_portable_path_in(&path, &owned)).await??;
    } else if crate::scanner::NodePm::from_method(&app.install_method).is_some() {
        // 包管理器自行管理全局目录与 shim：卸载并确认包目录已移除后只删记录，不触碰 YeZi 便携目录
        crate::installer::node_pm::uninstall_managed(&app).await?;
        let db = state.db()?;
        let hit =
            crate::installer::managed::remove_managed(&db, &app_id).map_err(|e| e.to_string())?;
        return Ok((hit, app.install_method));
    } else {
        // 安装版与系统导入版（含外部自定义目录）：仅定位并执行官方卸载程序，绝不自动删除外部目录
        run_official_uninstaller(&app).await?;
    }

    // 清理残余自有便携缓存目录（便携版覆盖自定义与默认目录，其余覆盖默认目录；均经 containment 校验）
    let dirs_to_clean = if is_portable_install_method(&app.install_method) {
        owned_portable_dirs
    } else {
        vec![crate::installer::dirs_or_fallback(&app.app_id)]
    };
    crate::installer::run_blocking(move || -> Result<(), String> {
        for app_dir in dirs_to_clean {
            if app_dir.exists() {
                if !is_safe_owned_dir_for_removal(&app_dir) {
                    return Err(format!(
                        "拒绝清理不安全的便携目录路径: {}",
                        app_dir.display()
                    ));
                }
                std::fs::remove_dir_all(&app_dir)
                    .map_err(|e| format!("清理便携缓存目录失败 ({}): {}", app_dir.display(), e))?;
            }
        }
        Ok(())
    })
    .await??;

    // 清理桌面快捷方式（同时清理 app_name 与 app_id 两种安全消毒名称）
    #[cfg(target_os = "windows")]
    cleanup_desktop_shortcuts(&app.app_name, &app.app_id);

    // 卸载核验通过后再移除数据库记录
    let db = state.db()?;
    let hit = crate::installer::managed::remove_managed(&db, &app_id).map_err(|e| e.to_string())?;
    Ok((hit, app.install_method))
}

#[tauri::command(rename_all = "camelCase")]
pub fn unmanage_app(state: State<'_, AppState>, app_id: String) -> AppResult<bool> {
    // 归一化入站 app_id
    let app_id = resolve_managed_app_id(&app_id)?;
    let db = state.db()?;
    Ok(crate::installer::managed::remove_managed(&db, &app_id)?)
}

#[cfg(test)]
mod portable_uninstall_safety_tests {
    use std::fs;

    #[test]
    fn uninstall_shared_dir_survives() {
        // 安全用例：解压到共享目录（如 Downloads 或 D:\Tools）的应用
        // 绝不能对共享目录触发 remove_dir_all 递归删除。
        let base = std::env::temp_dir().join(format!("yezi-red-shared-{}", std::process::id()));
        let shared = base.join("shared");
        let owned = base.join("owned").join("owner-repo");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&owned).unwrap();
        let exe = shared.join("app.exe");
        let precious = shared.join("precious.txt");
        fs::write(&exe, b"fake-exe").unwrap();
        fs::write(&precious, b"user data must survive").unwrap();

        super::cleanup_portable_path(&exe, &owned).unwrap();

        assert!(
            precious.exists(),
            "shared dir sibling file was wiped (data loss)"
        );
        assert!(shared.exists(), "shared dir itself was wiped (data loss)");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn uninstall_owned_dir_is_cleaned() {
        // 自有专属隔离目录（dirs_or_fallback 形态）必须被完整清理删除。
        let base = std::env::temp_dir().join(format!("yezi-green-owned-{}", std::process::id()));
        let owned = base.join("owned").join("owner-repo");
        fs::create_dir_all(&owned).unwrap();
        let exe = owned.join("app.exe");
        fs::write(&exe, b"fake-exe").unwrap();

        super::cleanup_portable_path(&exe, &owned).unwrap();

        assert!(
            !owned.exists(),
            "owned isolated dir should be fully cleaned"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn uninstall_owned_prefix_sibling_is_not_owned() {
        // 前缀边界：<base>/app2 绝不能被判定在 <base>/app 内部。
        let base = std::env::temp_dir().join(format!("yezi-prefix-{}", std::process::id()));
        let owned = base.join("app");
        let sibling = base.join("app2");
        fs::create_dir_all(&owned).unwrap();
        fs::create_dir_all(&sibling).unwrap();
        assert!(!super::is_owned_portable_dir(&sibling, &owned));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn portable_method_covers_zip_tarball_and_binary() {
        assert!(super::is_portable_install_method("portable_zip"));
        assert!(super::is_portable_install_method("portable_tarball"));
        assert!(super::is_portable_install_method("portable_binary"));
        assert!(!super::is_portable_install_method("msi"));
        assert!(!super::is_portable_install_method("setup_exe"));
        assert!(!super::is_portable_install_method("system_import"));
    }

    #[test]
    fn uninstall_custom_portable_dir_cleans_nested_owned_dir_without_touching_siblings() {
        let base = tempfile::tempdir().unwrap();
        let custom_base = base.path().join("custom-portable");
        let owned_dirs =
            super::resolve_owned_portable_dirs("owner/mytool", Some(custom_base.to_str().unwrap()));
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

        super::cleanup_portable_path_in(&exe, &owned_dirs).unwrap();

        assert!(
            !custom_app_dir.exists(),
            "custom portable dir (including outer folder & sibling DLLs) must be fully removed"
        );
        assert!(
            other_file.exists(),
            "other portable app in the same custom base must survive"
        );
    }

    #[tokio::test]
    async fn uninstall_external_custom_dir_system_import_never_deletes_user_directory() {
        let temp = tempfile::tempdir().unwrap();
        let custom_app_dir = temp.path().join("MyExternalGreenApp");
        fs::create_dir_all(&custom_app_dir).unwrap();
        let exe = custom_app_dir.join("uniquecustomapp999.exe");
        let user_data = custom_app_dir.join("user-config.ini");
        fs::write(&exe, b"fake").unwrap();
        fs::write(&user_data, b"important").unwrap();

        let app = crate::models::InstalledApp {
            app_id: "custom/uniquecustomapp999".to_string(),
            app_name: "UniqueCustomApp999".to_string(),
            version: "1.0.0".to_string(),
            version_source: crate::models::VersionSource::Auto,
            installed_at: 1_700_000_000,
            install_method: "system_import".to_string(),
            install_path: exe.to_string_lossy().to_string(),
            asset_name: "system_detected".to_string(),
            asset_sha256: "system_verified".to_string(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        };

        let err = super::run_official_uninstaller(&app)
            .await
            .expect_err("system_import without official uninstaller must return error");
        assert!(err.contains("从列表移除"));
        assert!(exe.exists(), "external binary must never be deleted");
        assert!(
            user_data.exists(),
            "external user directory and files must remain intact"
        );
    }
}

#[cfg(test)]
mod id_guard_tests {
    #[test]
    fn unmanage_rejects_unparseable_id() {
        // 无法解析的 id 必须直接报错拒绝，绝不可透传原始字符串。
        assert!(super::resolve_managed_app_id("").is_err());
        assert!(super::resolve_managed_app_id("   ").is_err());
        assert!(super::resolve_managed_app_id("not a valid id !!!").is_err());
    }

    #[test]
    fn unmanage_normalizes_to_canonical_id() {
        // 入口校验归一化，下游统一使用规范化 id。
        assert_eq!(
            super::resolve_managed_app_id("Owner/Repo").unwrap(),
            "owner/repo"
        );
        assert_eq!(
            super::resolve_managed_app_id("https://github.com/Owner/Repo").unwrap(),
            "owner/repo"
        );
    }
}

#[cfg(all(test, target_os = "windows"))]
mod desktop_shortcut_guard_tests {
    use std::fs;

    fn temp_dir_with(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yezi-lnk-{}-{}", tag, std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn existing_sanitized_shortcut_is_deletable() {
        let desktop = temp_dir_with("del");
        fs::write(desktop.join("My App.lnk"), b"lnk").unwrap();
        assert!(super::deletable_desktop_lnk(&desktop, "My App").is_some());
        fs::remove_dir_all(&desktop).unwrap();
    }

    #[test]
    fn traversal_name_resolves_inside_desktop_only() {
        // app_name 含 `..\` 时消毒把分隔符剥掉，解析结果必须仍落在 Desktop 内，
        // Desktop 之外的同名文件绝不可见。
        let desktop = temp_dir_with("traverse");
        let outside = temp_dir_with("outside");
        let outside_lnk = outside.join("....evil.lnk");
        fs::write(&outside_lnk, b"lnk").unwrap();
        fs::write(desktop.join("....evil.lnk"), b"lnk").unwrap();

        let resolved = super::deletable_desktop_lnk(&desktop, "..\\..\\evil");
        assert!(resolved.is_some());
        assert_eq!(resolved.unwrap().parent().unwrap(), desktop.as_path());
        assert!(outside_lnk.exists(), "file outside desktop must survive");

        fs::remove_dir_all(&desktop).unwrap();
        fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn missing_shortcut_resolves_none() {
        let desktop = temp_dir_with("missing");
        assert!(super::deletable_desktop_lnk(&desktop, "ghost app").is_none());
        fs::remove_dir_all(&desktop).unwrap();
    }

    #[test]
    fn cleanup_removes_both_app_name_and_sanitized_app_id_shortcuts() {
        let desktop = temp_dir_with("both");
        let name_lnk = desktop.join("PicGo.lnk");
        let id_lnk = desktop.join("molunerfinnpicgo.lnk");
        let unrelated_lnk = desktop.join("Other.lnk");
        let default_app_lnk = desktop.join("App.lnk");
        fs::write(&name_lnk, b"lnk").unwrap();
        fs::write(&id_lnk, b"lnk").unwrap();
        fs::write(&unrelated_lnk, b"lnk").unwrap();
        fs::write(&default_app_lnk, b"lnk").unwrap();

        super::cleanup_desktop_shortcuts_in(&desktop, "PicGo", "molunerfinn/picgo");

        assert!(!name_lnk.exists(), "app_name shortcut must be removed");
        assert!(
            !id_lnk.exists(),
            "sanitized app_id shortcut must be removed"
        );
        assert!(unrelated_lnk.exists(), "unrelated shortcut must survive");
        assert!(default_app_lnk.exists(), "App.lnk must survive");

        // 空名称不得误删 Desktop/App.lnk
        super::cleanup_desktop_shortcuts_in(&desktop, "   ", "");
        assert!(
            default_app_lnk.exists(),
            "empty input must not delete App.lnk"
        );

        fs::remove_dir_all(&desktop).unwrap();
    }
}
