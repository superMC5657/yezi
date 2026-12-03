//! 已纳管应用（`InstalledApp`）生命周期：盘点自愈、启动路径解析，以及安装/导入/卸载/规则变更后
//! `update_results` 判定快照的统一对齐。命令层只做参数校验与结果映射。

use crate::db::Database;
use crate::models::{InstalledApp, UpdateRule, VersionSource};
use crate::{AppResult, AppState};

/// 剥离纯粹非数字的仓库组件 tag 前缀（如 `rust-v0.167.0` → `0.167.0`、`sdk-typescript-v0.1.30` → `0.1.30`），
/// 保持复合非 SemVer tag（如 `v26.02-v1.5.7-R2`）原样不变以免误判。
fn strip_component_tag_prefix(raw: &str) -> &str {
    let bytes = raw.as_bytes();
    for (i, win) in bytes.windows(3).enumerate() {
        if win[0] == b'-' && (win[1] == b'v' || win[1] == b'V') && win[2].is_ascii_digit() {
            let prefix = &raw[..i];
            if !prefix.is_empty()
                && prefix.as_bytes()[0].is_ascii_alphabetic()
                && prefix
                    .bytes()
                    .all(|b| b.is_ascii_alphabetic() || matches!(b, b'-' | b'_'))
            {
                return &raw[i + 2..];
            }
        }
    }
    raw
}

/// 判断 `latest` 是否严格高于 `current`（SemVer 优先，4 段纯数字末段为 0 视为 3 段，2 段纯数字补 `.0`）。
/// 任一侧为空（版本未知）返回 `false`；仅两侧都不可解析为 SemVer 时退化为归一化字符串不等；
/// 单侧不可解析返回 `false` 以防误报。
pub fn is_version_newer(current: &str, latest: &str) -> bool {
    if current.trim().is_empty() || latest.trim().is_empty() {
        return false;
    }

    /// 归一化：去组件前缀与 `v`/`V` 前缀与空白；4 段式纯数字 MSI 且末段为 0 时截断为 3 段；
    /// 无后缀的 2 段纯数字（`0.16`、`10.38`）补成 3 段，以便与 PE 版本资源的 `0.15.0` 比较。
    fn normalize(s: &str) -> String {
        let stripped = strip_component_tag_prefix(s.trim());
        let clean = stripped.trim_start_matches(['v', 'V']).trim();
        let parts: Vec<&str> = clean.split('.').collect();
        if parts.len() == 2
            && parts.iter().all(|p| {
                !p.is_empty()
                    && p.bytes().all(|b| b.is_ascii_digit())
                    && (p.len() == 1 || !p.starts_with('0'))
            })
        {
            return format!("{}.{}.0", parts[0], parts[1]);
        }
        if parts.len() == 4
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            && parts[3].trim_start_matches('0').is_empty()
        {
            return parts[..3].join(".");
        }
        clean.to_string()
    }

    let cur = normalize(current);
    let lat = normalize(latest);
    match (semver::Version::parse(&cur), semver::Version::parse(&lat)) {
        (Ok(c), Ok(l)) => l > c,
        (Err(_), Err(_)) => cur != lat,
        _ => false,
    }
}

/// 判断是否应提示此更新（应用冻结与跳过版本规则；隐藏应用仍保留以便规则管理跳过版本）。
pub fn should_include_update(
    current_version: &str,
    latest_version: &str,
    rule: Option<&UpdateRule>,
) -> bool {
    if let Some(r) = rule {
        if r.is_frozen {
            return false;
        }
        if let Some(ref skipped) = r.skipped_version {
            let clean_skipped = skipped.trim_start_matches('v').trim();
            let clean_latest = latest_version.trim_start_matches('v').trim();
            if clean_skipped == clean_latest {
                return false;
            }
        }
    }
    is_version_newer(current_version, latest_version)
}

/// 用上次查到的远端版本按给定本地版本与当前规则重算判定行；无判定行或版本未知时删行，等下次检查。
pub(super) fn rebase_cached_update(db: &Database, app_id: &str, version: &str) {
    let latest = db
        .get_cached_update_version(app_id)
        .ok()
        .flatten()
        .map(|(latest, _)| latest);
    match latest {
        Some(latest) if !version.trim().is_empty() => {
            let rule = db.get_rule(app_id).ok().flatten();
            let has_update = should_include_update(version, &latest, rule.as_ref());
            let _ = db.rebase_update_result(app_id, version, has_update);
        }
        _ => {
            let _ = db.remove_update_result(app_id);
        }
    }
}

/// 规则变更后按已安装版本对齐判定行（未安装即删行）。
fn realign_update_result(db: &Database, app_id: &str) {
    let installed = db.get_installed_app(app_id).ok().flatten();
    let version = installed.map(|a| a.version).unwrap_or_default();
    rebase_cached_update(db, app_id, &version);
}

/// 记录安装或纳管导入：新版本即当前，旧判定行过期删除（下次检查重建）。
pub fn record_installed(db: &Database, app: &InstalledApp) -> rusqlite::Result<()> {
    db.save_installed_app(app)?;
    let _ = db.remove_update_result(&app.app_id);
    Ok(())
}

/// 卸载或取消纳管：删除安装记录，命中时同步删除判定行；返回是否命中。
pub fn remove_managed(db: &Database, app_id: &str) -> rusqlite::Result<bool> {
    let hit = db.remove_installed_app(app_id)?;
    if hit {
        let _ = db.remove_update_result(app_id);
    }
    Ok(hit)
}

/// 该已装应用是否允许手动设置/修改或重新探测版本：
/// Node 全局包版本由 `package.json` 同步；静态自动识别与 YeZi 安装的版本不可手动覆写。
pub(crate) fn is_version_editable(app: &InstalledApp) -> bool {
    if crate::scanner::NodePm::from_method(&app.install_method).is_some() {
        return false;
    }
    app.version.trim().is_empty() || app.version_source.is_editable()
}

/// 校验该已装应用是否允许手动设置或探测版本，统一返回对应业务提示。
pub(crate) fn ensure_version_editable(app: &InstalledApp, for_probe: bool) -> Result<(), String> {
    if crate::scanner::NodePm::from_method(&app.install_method).is_some() {
        return Err(if for_probe {
            "包管理器托管的应用版本取自 package.json，无需探测"
        } else {
            "包管理器托管的应用版本取自 package.json，不支持手动修改"
        }
        .to_string());
    }
    if !is_version_editable(app) {
        return Err(if for_probe {
            "该应用已有版本号，无需探测"
        } else {
            "该应用由系统或安装器自动识别版本，不支持手动修改"
        }
        .to_string());
    }
    Ok(())
}

/// 校验手动输入的版本号（空字符串表示清空回「版本未知」）。
fn validate_manual_version(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 64 {
        return Err("版本号过长（最多 64 个字符）".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("版本号不能包含空白或控制字符".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err("版本号仅支持 ASCII 字母、数字及 . - _ +".to_string());
    }
    if !trimmed.chars().any(|c| c.is_ascii_digit()) {
        return Err("版本号至少需包含一位数字".to_string());
    }
    Ok(trimmed.to_string())
}

/// 手动设置或清空已纳管应用的版本号，并重算更新判定快照。
pub fn set_installed_version(
    db: &Database,
    app_id: &str,
    raw_version: &str,
) -> Result<String, String> {
    let mut app = db
        .get_installed_app(app_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("未找到已安装或管理的应用: {app_id}"))?;

    ensure_version_editable(&app, false)?;

    let cleaned = validate_manual_version(raw_version)?;
    app.version = cleaned.clone();
    app.version_source = VersionSource::Manual;
    db.save_installed_app(&app).map_err(|e| e.to_string())?;
    rebase_cached_update(db, &app.app_id, &cleaned);
    Ok(cleaned)
}

/// 设置跳过版本并对齐判定行。
pub fn set_app_skip_version(
    db: &Database,
    app_id: &str,
    version: Option<&str>,
) -> rusqlite::Result<()> {
    db.set_skip_version(app_id, version)?;
    realign_update_result(db, app_id);
    Ok(())
}

/// 设置冻结状态并对齐判定行。
pub fn set_app_frozen(db: &Database, app_id: &str, is_frozen: bool) -> rusqlite::Result<()> {
    db.set_frozen_status(app_id, is_frozen)?;
    realign_update_result(db, app_id);
    Ok(())
}

/// 设置隐藏状态并对齐判定行。
pub fn set_app_hidden(db: &Database, app_id: &str, is_hidden: bool) -> rusqlite::Result<()> {
    db.set_hidden_status(app_id, is_hidden)?;
    realign_update_result(db, app_id);
    Ok(())
}

/// 启动时探测到真实路径与记录不同则回写（加速下次启动）；仅路径变化，判定行不受影响。
fn backfill_install_path(
    state: &AppState,
    installed: &Option<InstalledApp>,
    recorded: &str,
    found: &str,
) {
    let Some(mut updated) = installed.clone() else {
        return;
    };
    if recorded == found {
        return;
    }
    if let Ok(db) = state.db() {
        updated.install_path = found.to_string();
        let _ = db.save_installed_app(&updated);
    }
}

/// 盘点自愈产物：刷新后的列表、需回写的行、版本被更正的应用与幽灵应用。
struct InstalledRefresh {
    apps: Vec<InstalledApp>,
    updated: Vec<InstalledApp>,
    /// 本地版本被更正的应用：(app_id, 新版本)，其判定行按新版本重算
    corrected_versions: Vec<(String, String)>,
    ghost_app_ids: Vec<String>,
}

/// 已安装应用列表（含路径自愈、导入版本更正与幽灵隐藏）：
/// 短锁读库 → 阻塞线程池做注册表枚举与文件系统探测 → 有变更时再取短锁回写。
pub async fn load_installed_apps(state: &AppState) -> AppResult<Vec<InstalledApp>> {
    let mut apps = {
        let db = state.db()?;
        db.get_installed_apps().map_err(|e| e.to_string())?
    };
    fill_installed_icons(state, &mut apps);

    let refresh = super::run_blocking(move || refresh_installed_apps(apps)).await?;
    {
        let db = state.db()?;
        apply_refresh_writes(&db, &refresh);
    }
    // 只读扫描不删除数据库记录，幽灵应用仅在返回视图中隐藏。
    if !refresh.ghost_app_ids.is_empty() {
        let mut ev = crate::z_log::WideEvent::new("installer", "ghosts hidden");
        ev.field("count", refresh.ghost_app_ids.len());
        ev.warn();
    }
    Ok(hide_ghost_apps(refresh.apps, &refresh.ghost_app_ids))
}

/// 自愈结果回写：变更行落库，版本被更正的应用按新版本重算判定行。
fn apply_refresh_writes(db: &Database, refresh: &InstalledRefresh) {
    for updated in &refresh.updated {
        let _ = db.save_installed_app(updated);
    }
    for (app_id, version) in &refresh.corrected_versions {
        rebase_cached_update(db, app_id, version);
    }
}

/// 从返回视图中过滤幽灵应用，同时保留数据库记录。
pub(crate) fn hide_ghost_apps(apps: Vec<InstalledApp>, ghost_ids: &[String]) -> Vec<InstalledApp> {
    apps.into_iter()
        .filter(|a| !ghost_ids.iter().any(|g| g == &a.app_id))
        .collect()
}

/// 图标补全：收录项取目录官方图标，其余取 `app_details` 摘要（单次分片查询，不读 README 等大字段）。
fn fill_installed_icons(state: &AppState, apps: &mut [InstalledApp]) {
    let mut detail_ids: Vec<String> = Vec::new();
    for app in apps.iter_mut().filter(|a| a.icon.is_none()) {
        if let Some(item) = state.catalog.get_catalog_item(&app.app_id) {
            app.icon = Some(item.icon);
            app.icon_bg = Some(item.icon_bg);
        } else {
            detail_ids.push(app.app_id.clone());
        }
    }
    if detail_ids.is_empty() {
        return;
    }
    let details = match state.db() {
        Ok(db) => db
            .get_app_detail_summaries_batch(&detail_ids, false)
            .unwrap_or_default(),
        Err(_) => return,
    };
    for app in apps.iter_mut().filter(|a| a.icon.is_none()) {
        let Some(detail) = details.get(app.app_id.trim()) else {
            continue;
        };
        if !detail.core.icon.trim().is_empty() {
            app.icon = Some(detail.core.icon.clone());
        }
        if !detail.core.icon_bg.trim().is_empty() {
            app.icon_bg = Some(detail.core.icon_bg.clone());
        }
    }
}

/// 路径自愈、导入版本与安装时间更正（零 DB；注册表只在有导入应用时枚举一次）。
fn refresh_installed_apps(mut apps: Vec<InstalledApp>) -> InstalledRefresh {
    let mut updated = Vec::new();
    let mut corrected_versions: Vec<(String, String)> = Vec::new();
    let mut ghost_app_ids = Vec::new();
    let mut registry_entries: Option<Vec<crate::scanner::ScannedRawApp>> = None;

    for app in &mut apps {
        let mut app_changed = false;

        if crate::scanner::NodePm::from_method(&app.install_method).is_some() {
            let pkg_dir = std::path::Path::new(&app.install_path);
            if let Some(meta) = super::node_pm::read_package_meta(pkg_dir) {
                if !meta.version.trim().is_empty()
                    && !crate::scanner::version::same_version(&meta.version, &app.version)
                {
                    corrected_versions.push((app.app_id.clone(), meta.version.clone()));
                    app.version = meta.version;
                    app_changed = true;
                }
                if let Some(real_time) =
                    crate::scanner::AppScanner::detect_path_installed_at(&app.install_path)
                {
                    if real_time != app.installed_at && real_time > 0 {
                        app.installed_at = real_time;
                        app_changed = true;
                    }
                }
            } else {
                ghost_app_ids.push(app.app_id.clone());
            }
            if app_changed {
                updated.push(app.clone());
            }
            continue;
        }

        let is_empty = app.install_path.trim().is_empty();
        let not_exist = !is_empty && !std::path::Path::new(&app.install_path).exists();
        if is_empty || not_exist {
            if let Some(repaired_path) = crate::scanner::AppScanner::resolve_installed_app_path(
                &app.app_name,
                &app.app_id,
                None,
            ) {
                app.install_path = repaired_path.clone();
                if app.uninstall_command.is_none() {
                    // 本轮已枚举过注册表（存在系统导入应用）时复用，不再逐个应用重扫卸载表。
                    app.uninstall_command = super::paths::resolve_uninstaller_command_in(
                        &app.app_name,
                        &app.app_id,
                        &repaired_path,
                        None,
                        registry_entries.as_deref(),
                    );
                }
                app_changed = true;
            } else {
                // 原路径失效且全盘嗅探找不到主程序：已被外部渠道卸载，视图中隐藏。
                ghost_app_ids.push(app.app_id.clone());
            }
        }

        // 核对系统扫描源（Windows 注册表/Scoop/PE、macOS Info.plist、Linux desktop/包管理器/AppImage）的版本信息；
        // 无静态版本且主程序仍存在时，将存量 `auto` 归位为 `manual` 以便用户修正。
        if is_scanned_import(app) {
            let entries =
                registry_entries.get_or_insert_with(crate::scanner::AppScanner::scan_system_apps);
            if reconcile_scanned_import_version(
                app,
                entries,
                crate::scanner::AppScanner::read_exe_version,
                &mut corrected_versions,
            ) {
                app_changed = true;
            }
        }

        // 导入路径只盖当前时刻，此处按可执行文件反查真实安装时间（Windows 复用本轮注册表条目）。
        if app.install_method == "system_import" {
            let detected = if cfg!(target_os = "windows") {
                let entries = registry_entries
                    .get_or_insert_with(crate::scanner::AppScanner::scan_system_apps);
                crate::scanner::AppScanner::detect_installed_at_from_entries(
                    entries,
                    &app.install_path,
                )
            } else {
                crate::scanner::AppScanner::detect_path_installed_at(&app.install_path)
            };
            if let Some(real_time) = detected {
                if real_time != app.installed_at && real_time > 0 {
                    app.installed_at = real_time;
                    app_changed = true;
                }
            }
        }

        if app_changed {
            updated.push(app.clone());
        }
    }

    InstalledRefresh {
        apps,
        updated,
        corrected_versions,
        ghost_app_ids,
    }
}

/// 刷新探测到的版本是否应覆盖记录：空探测结果（注册表与版本资源都没有）不得冲掉
/// 已有版本，否则手动探测出的版本会在下次刷新时丢失。
fn should_apply_detected_version(detected: &str, current: &str) -> bool {
    !detected.trim().is_empty() && !crate::scanner::version::same_version(detected, current)
}

fn is_scanned_import(app: &InstalledApp) -> bool {
    app.install_method == "system_import"
        || (app.install_method == "portable_zip"
            && app.asset_name == "portable_detected"
            && app.asset_sha256 == "system_verified")
}

fn detect_static_version_for_import(
    entries: &[crate::scanner::ScannedRawApp],
    app_name: &str,
    install_path: &str,
    read_exe: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    if let Some(v) =
        crate::scanner::AppScanner::detect_installed_version(entries, install_path, &read_exe)
            .filter(|v| !v.trim().is_empty())
    {
        return Some(v);
    }
    let clean = crate::scanner::version::unquote_path(install_path);
    if clean.is_empty() {
        return None;
    }
    let path = std::path::Path::new(clean);
    if path.is_file() {
        return read_exe(clean).filter(|v| !v.trim().is_empty());
    }
    if path.is_dir() {
        let config = crate::scanner::ScanConfig::from(app_name);
        if let Some(exe) = crate::scanner::AppScanner::find_exe_in_directory(path, &config) {
            return read_exe(&exe).filter(|v| !v.trim().is_empty());
        }
    }
    None
}

/// 核对导入应用的静态版本源（覆盖 Windows 注册表/Scoop/PE、macOS `Info.plist`、Linux desktop/包管理器/AppImage）：
/// 有静态版本时同步版本并标记为 `auto`；无静态版本且主程序仍存在时，将存量 `auto` 归位为 `manual`（不覆盖已有版本）。
fn reconcile_scanned_import_version(
    app: &mut InstalledApp,
    entries: &[crate::scanner::ScannedRawApp],
    read_exe: impl Fn(&str) -> Option<String>,
    corrected_versions: &mut Vec<(String, String)>,
) -> bool {
    let mut changed = false;
    if let Some(detected) =
        detect_static_version_for_import(entries, &app.app_name, &app.install_path, read_exe)
    {
        if should_apply_detected_version(&detected, &app.version) {
            corrected_versions.push((app.app_id.clone(), detected.clone()));
            app.version = detected;
            changed = true;
        }
        if app.version_source != VersionSource::Auto {
            app.version_source = VersionSource::Auto;
            changed = true;
        }
    } else {
        let clean = crate::scanner::version::unquote_path(&app.install_path);
        if !clean.is_empty()
            && std::path::Path::new(clean).exists()
            && app.version_source == VersionSource::Auto
        {
            app.version_source = VersionSource::Manual;
            changed = true;
        }
    }
    changed
}

/// 路径是否像下载临时目录或安装包（直接运行会调起安装向导），启动与探测版本都不碰它。
pub(crate) fn is_temp_installer_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.contains(r"\temp\")
        || lower.contains(r"/temp/")
        || [
            "-setup.exe",
            "_setup.exe",
            "-installer.exe",
            ".msi",
            ".dmg",
            ".deb",
            ".rpm",
        ]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

fn spawn_in_parent_dir(exe_path: &std::path::Path, err_ctx: &str) -> Result<(), String> {
    let parent = exe_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    std::process::Command::new(exe_path)
        .current_dir(parent)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{}: {}", err_ctx, e))
}

/// 解析并启动应用主程序（阻塞；须在阻塞线程池调用）：记录路径直启 → 真实路径探测 →
/// 便携目录 → Windows 桌面快捷方式 → Linux desktop Exec / PATH；探测命中的新路径回写记录。
pub fn launch_installed_app(state: &AppState, app_id: &str) -> AppResult<bool> {
    let installed_app_opt = {
        let db = state.db()?;
        db.get_installed_app(app_id).map_err(|e| e.to_string())?
    };

    let (app_name, target_path, catalog_repo) = if let Some(ref app) = installed_app_opt {
        let clean_path = app.install_path.trim().trim_matches('"').to_string();
        if crate::scanner::NodePm::from_method(&app.install_method).is_some() {
            super::node_pm::launch_managed_cli(app)?;
            return Ok(true);
        }
        (app.app_name.clone(), clean_path, None)
    } else if let Some(c) = state.catalog.get_catalog_item(app_id) {
        let p =
            crate::scanner::AppScanner::resolve_installed_app_path(&c.name, &c.id, Some(&c.repo))
                .unwrap_or_default();
        (c.name, p, Some(c.repo))
    } else {
        return Err(format!("未找到已安装或管理的应用: {}", app_id).into());
    };

    let path_obj = std::path::Path::new(&target_path);
    // 临时下载目录中的安装包不直启，避免误重新调起安装向导。
    let is_temp_installer = is_temp_installer_path(&target_path);

    if !is_temp_installer {
        #[cfg(target_os = "macos")]
        if path_obj.exists()
            && ((path_obj.is_dir() && target_path.ends_with(".app")) || path_obj.is_file())
        {
            std::process::Command::new("open")
                .arg(&target_path)
                .spawn()
                .map_err(|e| format!("启动 macOS 应用程序失败: {}", e))?;
            return Ok(true);
        }

        if path_obj.is_file() {
            let ext = path_obj
                .extension()
                .map_or("", |e| e.to_str().unwrap_or(""));
            if ext.eq_ignore_ascii_case("lnk") {
                #[cfg(target_os = "windows")]
                {
                    std::process::Command::new("explorer.exe")
                        .arg(&target_path)
                        .spawn()
                        .map_err(|e| format!("调起快捷方式失败: {}", e))?;
                    return Ok(true);
                }
            } else if ext.eq_ignore_ascii_case("exe") {
                spawn_in_parent_dir(path_obj, "启动应用程序失败")?;
                return Ok(true);
            } else if ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("ps1") {
                super::node_pm::launch_cli_in_terminal(&super::node_pm::CliLaunch::Script(
                    path_obj.to_path_buf(),
                ))?;
                return Ok(true);
            } else {
                // .desktop 交给下方 Exec 解析直启，不把桌面文件当二进制执行。
                #[cfg(target_os = "linux")]
                {
                    if !ext.eq_ignore_ascii_case("desktop") {
                        let _ = std::process::Command::new("chmod")
                            .arg("+x")
                            .arg(path_obj)
                            .status();
                        spawn_in_parent_dir(path_obj, "启动 Linux 应用程序失败")?;
                        return Ok(true);
                    }
                }
            }
        }
    }

    // 探测真实可执行路径
    let candidate_exe = crate::scanner::AppScanner::resolve_installed_app_path(
        &app_name,
        app_id,
        catalog_repo.as_deref(),
    )
    .or_else(|| {
        crate::scanner::AppScanner::resolve_executable_path(
            if target_path.is_empty() {
                None
            } else {
                Some(&target_path)
            },
            None,
            &app_name,
        )
    });
    if let Some(exe_str) = candidate_exe {
        let exe_path = std::path::Path::new(&exe_str);
        if exe_path.is_file() {
            spawn_in_parent_dir(exe_path, "启动应用程序失败")?;
            backfill_install_path(state, &installed_app_opt, &target_path, &exe_str);
            return Ok(true);
        }
    }

    // 便携应用目录
    let portable_dir = super::dirs_or_fallback(app_id);
    if portable_dir.is_dir() {
        if let Some(exe_str) = crate::scanner::AppScanner::resolve_executable_path(
            Some(&portable_dir.to_string_lossy()),
            None,
            &app_name,
        ) {
            let exe_path = std::path::Path::new(&exe_str);
            if exe_path.is_file() {
                spawn_in_parent_dir(exe_path, "启动便携版失败")?;
                return Ok(true);
            }
        }
    }

    #[cfg(target_os = "windows")]
    if let Some(lnk) = super::paths::find_desktop_shortcut(&app_name, app_id) {
        std::process::Command::new("explorer.exe")
            .arg(lnk.to_string_lossy().to_string())
            .spawn()
            .map_err(|e| format!("通过快捷方式启动失败: {}", e))?;
        return Ok(true);
    }

    // Linux 兜底：desktop Exec 或 PATH 查找并启动。
    #[cfg(target_os = "linux")]
    {
        let catalog_ids = state
            .catalog
            .get_catalog_item(app_id)
            .map(|cat| cat.get_native_identifiers())
            .unwrap_or_default();
        let (_, bare_names) = crate::scanner::AppScanner::linux_candidate_names(
            &catalog_ids,
            &[app_name.clone(), app_id.to_string()],
        );
        for found in super::paths::linux_binary_candidates(&bare_names) {
            let exe_path = std::path::Path::new(&found);
            if !exe_path.is_file() {
                continue;
            }
            spawn_in_parent_dir(exe_path, &format!("启动失败 ({})", found))?;
            backfill_install_path(state, &installed_app_opt, &target_path, &found);
            return Ok(true);
        }

        // 记录路径为空时给出可排查的候选路径。
        if target_path.is_empty() {
            let hints: Vec<String> = [app_name.as_str(), app_id]
                .into_iter()
                .filter_map(|cand| {
                    let base = cand
                        .rsplit('/')
                        .next()
                        .unwrap_or(cand)
                        .trim()
                        .to_lowercase();
                    let p = std::path::PathBuf::from("/usr/bin").join(&base);
                    (base.len() >= 2 && p.is_file()).then(|| p.to_string_lossy().to_string())
                })
                .collect();
            let hint_text = if hints.is_empty() {
                "（已尝试 PATH/which、/usr/bin/<名称>、/opt/<名称>/* 与 *.desktop Exec，均未命中）"
                    .to_string()
            } else {
                format!("（发现候选: {}，但嗅探未通过校验）", hints.join(", "))
            };
            return Err(format!(
                "未能定位到该软件的可执行程序。\n记录路径: 无 {}\n应用: {} ({})\n建议检查软件是否已被重命名或移动位置，或重新扫描添加。",
                hint_text, app_name, app_id
            ).into());
        }
    }

    Err(format!(
        "未能定位到该软件的可执行程序。\n记录路径: {}\n建议检查软件是否已被重命名或移动位置，或重新扫描添加。",
        if target_path.is_empty() { "无" } else { &target_path }
    ).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn sample_app(id: &str, version: &str) -> InstalledApp {
        InstalledApp {
            app_id: id.to_string(),
            app_name: format!("{}-name", id),
            version: version.to_string(),
            version_source: VersionSource::Auto,
            installed_at: 0,
            install_method: "portable_zip".to_string(),
            install_path: String::new(),
            asset_name: "a.zip".to_string(),
            asset_sha256: "x".to_string(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        }
    }

    fn seed_update_row(db: &Database, id: &str, installed: &str, latest: &str, has_update: bool) {
        db.save_update_check(&crate::db::UpdateCheckRow {
            app_id: id.to_string(),
            app_name: format!("{id}-name"),
            installed_version: installed.to_string(),
            latest_version: latest.to_string(),
            has_update,
            changelog: "notes".to_string(),
            icon: None,
            icon_bg: None,
            checked_at: 1,
        })
        .unwrap();
    }

    fn has_update(db: &Database, id: &str) -> Option<bool> {
        db.query_scalar_opt::<i64, _>(
            "SELECT has_update FROM update_results WHERE app_id = ?1",
            [id],
        )
        .unwrap()
        .map(|v| v != 0)
    }

    #[test]
    fn record_installed_saves_app_and_drops_stale_update_row() {
        let db = Database::open_in_memory().unwrap();
        seed_update_row(&db, "o/a", "1.0.0", "1.1.0", true);

        record_installed(&db, &sample_app("o/a", "1.1.0")).unwrap();

        assert_eq!(
            db.get_installed_app("o/a").unwrap().unwrap().version,
            "1.1.0"
        );
        assert_eq!(has_update(&db, "o/a"), None);
    }

    #[test]
    fn remove_managed_drops_record_and_update_row_only_on_hit() {
        let db = Database::open_in_memory().unwrap();
        record_installed(&db, &sample_app("o/a", "1.0.0")).unwrap();
        seed_update_row(&db, "o/a", "1.0.0", "1.1.0", true);
        seed_update_row(&db, "o/orphan", "1.0.0", "1.1.0", true);

        assert!(remove_managed(&db, "o/a").unwrap());
        assert!(db.get_installed_app("o/a").unwrap().is_none());
        assert_eq!(has_update(&db, "o/a"), None);

        assert!(!remove_managed(&db, "o/orphan").unwrap());
        assert_eq!(has_update(&db, "o/orphan"), Some(true));
    }

    #[test]
    fn rule_changes_realign_cached_update_snapshot() {
        let db = Database::open_in_memory().unwrap();
        record_installed(&db, &sample_app("o/a", "1.0.0")).unwrap();
        seed_update_row(&db, "o/a", "1.0.0", "v1.1.0", true);

        set_app_frozen(&db, "o/a", true).unwrap();
        assert_eq!(has_update(&db, "o/a"), Some(false));
        set_app_frozen(&db, "o/a", false).unwrap();
        assert_eq!(has_update(&db, "o/a"), Some(true));

        set_app_skip_version(&db, "o/a", Some("1.1.0")).unwrap();
        assert_eq!(has_update(&db, "o/a"), Some(false));
        set_app_skip_version(&db, "o/a", None).unwrap();
        assert_eq!(has_update(&db, "o/a"), Some(true));

        // 隐藏不影响判定（供「已隐藏」签管理跳过版本）。
        set_app_hidden(&db, "o/a", true).unwrap();
        assert_eq!(has_update(&db, "o/a"), Some(true));
        assert!(db.get_rule("o/a").unwrap().unwrap().is_hidden);
    }

    #[test]
    fn rule_change_for_uninstalled_app_drops_orphan_snapshot() {
        let db = Database::open_in_memory().unwrap();
        seed_update_row(&db, "o/gone", "1.0.0", "1.1.0", true);

        set_app_frozen(&db, "o/gone", false).unwrap();

        assert_eq!(has_update(&db, "o/gone"), None);
    }

    #[test]
    fn refresh_writes_persist_rows_and_rebase_corrected_versions() {
        let db = Database::open_in_memory().unwrap();
        record_installed(&db, &sample_app("o/a", "1.0.0")).unwrap();
        record_installed(&db, &sample_app("o/b", "1.0.0")).unwrap();
        seed_update_row(&db, "o/a", "1.0.0", "1.2.0", true);
        let mut healed = sample_app("o/b", "1.0.0");
        healed.install_path = "C:\\healed\\b.exe".to_string();

        apply_refresh_writes(
            &db,
            &InstalledRefresh {
                apps: Vec::new(),
                updated: vec![sample_app("o/a", "1.2.0"), healed],
                corrected_versions: vec![("o/a".to_string(), "1.2.0".to_string())],
                ghost_app_ids: Vec::new(),
            },
        );

        assert_eq!(
            db.get_installed_app("o/a").unwrap().unwrap().version,
            "1.2.0"
        );
        assert_eq!(has_update(&db, "o/a"), Some(false));
        assert_eq!(
            db.get_installed_app("o/b").unwrap().unwrap().install_path,
            "C:\\healed\\b.exe"
        );
    }

    #[test]
    fn hide_ghost_apps_filters_view_only() {
        let apps = vec![
            sample_app("owner/healthy", "1"),
            sample_app("owner/ghost", "1"),
        ];
        let out = hide_ghost_apps(apps.clone(), &["owner/ghost".to_string()]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].app_id, "owner/healthy");
        assert_eq!(hide_ghost_apps(apps, &[]).len(), 2);
    }

    #[test]
    fn blank_detection_never_overwrites_a_recorded_version() {
        assert!(!should_apply_detected_version("", "1.2.3"));
        assert!(!should_apply_detected_version("  ", "1.2.3"));
        assert!(!should_apply_detected_version("v1.2.3", "1.2.3"));
        assert!(should_apply_detected_version("1.2.4", "1.2.3"));
        assert!(should_apply_detected_version("1.2.3", ""));
    }

    #[test]
    fn temp_installer_paths_are_recognised() {
        assert!(is_temp_installer_path(
            r"C:\Users\a\AppData\Local\Temp\x\app.exe"
        ));
        assert!(is_temp_installer_path(r"D:\dl\Foo-Setup.exe"));
        assert!(is_temp_installer_path("/home/a/pkg.deb"));
        assert!(!is_temp_installer_path(r"D:\Apps\Foo\foo.exe"));
    }

    #[test]
    fn is_version_newer_is_false_when_either_side_is_blank() {
        assert!(!is_version_newer("", "1.2.3"));
        assert!(!is_version_newer("  ", "v26.02-v1.5.7-R2"));
        assert!(!is_version_newer("", "nightly"));
        assert!(!is_version_newer("1.2.3", ""));
        assert!(!is_version_newer("", ""));
    }

    #[test]
    fn is_version_newer_strips_component_tag_prefixes_safely() {
        assert!(is_version_newer("0.166.0", "rust-v0.167.0"));
        assert!(!is_version_newer("0.167.0", "rust-v0.167.0"));
        assert!(is_version_newer("0.1.29", "sdk-typescript-v0.1.30"));
        assert!(!is_version_newer("1.0.0", "v26.02-v1.5.7-R2"));
    }

    #[test]
    fn refresh_installed_apps_syncs_node_pm_package_json_and_ghosts_when_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let pkg_dir = tmp.path().join("@openai").join("codex");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(
            pkg_dir.join("package.json"),
            r#"{"name":"@openai/codex","version":"0.9.5","bin":{"codex":"bin/codex.js"}}"#,
        )
        .unwrap();

        let mut app = sample_app("openai/codex", "0.9.0");
        app.install_method = "npm".to_string();
        app.install_path = pkg_dir.to_string_lossy().to_string();
        app.asset_name = "@openai/codex".to_string();

        let refreshed = refresh_installed_apps(vec![app.clone()]);
        assert!(refreshed.ghost_app_ids.is_empty());
        assert_eq!(refreshed.apps[0].version, "0.9.5");
        assert_eq!(
            refreshed.corrected_versions,
            vec![("openai/codex".to_string(), "0.9.5".to_string())]
        );
        assert_eq!(refreshed.updated.len(), 1);

        // 删除 package.json 模拟用户在终端外部卸载，刷新后记为幽灵隐藏
        std::fs::remove_file(pkg_dir.join("package.json")).unwrap();
        let ghosted = refresh_installed_apps(vec![app]);
        assert_eq!(ghosted.ghost_app_ids, vec!["openai/codex".to_string()]);
    }

    #[test]
    fn set_installed_version_updates_editable_records_and_rebases_updates() {
        let db = Database::open_in_memory().unwrap();

        let mut app = sample_app("o/macast", "192.168.1.20");
        app.install_method = "system_import".to_string();
        app.version_source = VersionSource::Probed;
        record_installed(&db, &app).unwrap();
        seed_update_row(&db, "o/macast", "192.168.1.20", "v0.8.0", false);

        // 非法字符与自动识别源应拒绝
        assert!(set_installed_version(&db, "o/macast", "bad version").is_err());
        assert!(set_installed_version(&db, "o/macast", "abc").is_err());

        // 设为实际较旧版本：写回 manual 且重算为有更新
        let saved = set_installed_version(&db, "o/macast", " 0.7.0 ").unwrap();
        assert_eq!(saved, "0.7.0");
        let stored = db.get_installed_app("o/macast").unwrap().unwrap();
        assert_eq!(stored.version, "0.7.0");
        assert_eq!(stored.version_source, VersionSource::Manual);
        assert_eq!(has_update(&db, "o/macast"), Some(true));

        // 设为最新同版本：重算为无更新
        set_installed_version(&db, "o/macast", "0.8.0").unwrap();
        assert_eq!(has_update(&db, "o/macast"), Some(false));

        // 清空版本：恢复版本未知并删除判定行
        let cleared = set_installed_version(&db, "o/macast", "   ").unwrap();
        assert_eq!(cleared, "");
        assert_eq!(
            db.get_installed_app("o/macast").unwrap().unwrap().version,
            ""
        );
        assert_eq!(has_update(&db, "o/macast"), None);

        // 自动识别与 NodePm 拒绝手动修改
        let auto_app = sample_app("o/auto", "1.0.0");
        record_installed(&db, &auto_app).unwrap();
        assert!(set_installed_version(&db, "o/auto", "2.0.0")
            .unwrap_err()
            .contains("自动识别"));

        let mut npm_app = sample_app("o/npm", "");
        npm_app.install_method = "npm".to_string();
        record_installed(&db, &npm_app).unwrap();
        assert!(set_installed_version(&db, "o/npm", "2.0.0")
            .unwrap_err()
            .contains("package.json"));
    }

    #[test]
    fn reconcile_scanned_import_version_recovers_legacy_and_restores_auto() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("Macast.exe");
        std::fs::write(&exe, b"fake").unwrap();

        let mut legacy_macast = sample_app("xfangfang/Macast", "192.168.1.20");
        legacy_macast.install_method = "system_import".to_string();
        legacy_macast.install_path = exe.to_string_lossy().to_string();
        legacy_macast.version_source = VersionSource::Auto;

        // 无静态条目且无 PE 版本资源：保留已有版本不丢失，但将 auto 归位为 manual 以开放修改
        let mut corrected = Vec::new();
        let changed =
            reconcile_scanned_import_version(&mut legacy_macast, &[], |_| None, &mut corrected);
        assert!(changed);
        assert_eq!(legacy_macast.version, "192.168.1.20");
        assert_eq!(legacy_macast.version_source, VersionSource::Manual);
        assert!(corrected.is_empty());

        // 一旦后续版本带上了 PE 版本资源或系统条目版本，同步版本并置回 auto
        let mut corrected2 = Vec::new();
        let changed2 = reconcile_scanned_import_version(
            &mut legacy_macast,
            &[],
            |_| Some("0.7.1".to_string()),
            &mut corrected2,
        );
        assert!(changed2);
        assert_eq!(legacy_macast.version, "0.7.1");
        assert_eq!(legacy_macast.version_source, VersionSource::Auto);
        assert_eq!(
            corrected2,
            vec![("xfangfang/Macast".to_string(), "0.7.1".to_string())]
        );

        // 非 PE 场景（如 macOS/Linux 系统条目）：静态条目无版本时归位 manual，有版本时保持 auto
        let unix_bin = tmp.path().join("tool");
        std::fs::write(&unix_bin, b"bin").unwrap();
        let unix_path = unix_bin.to_string_lossy().to_string();
        let mut unix_app = sample_app("o/unix-tool", "1.0.0");
        unix_app.install_method = "system_import".to_string();
        unix_app.install_path = unix_path.clone();
        unix_app.version_source = VersionSource::Auto;

        let mut unix_corrected = Vec::new();
        assert!(reconcile_scanned_import_version(
            &mut unix_app,
            &[],
            |_| None,
            &mut unix_corrected,
        ));
        assert_eq!(unix_app.version_source, VersionSource::Manual);

        let entry = crate::scanner::ScannedRawApp {
            display_name: "unix-tool".to_string(),
            display_version: "1.1.0".to_string(),
            install_location: Some(unix_path),
            ..Default::default()
        };
        assert!(reconcile_scanned_import_version(
            &mut unix_app,
            &[entry],
            |_| None,
            &mut unix_corrected,
        ));
        assert_eq!(unix_app.version, "1.1.0");
        assert_eq!(unix_app.version_source, VersionSource::Auto);
    }
}
