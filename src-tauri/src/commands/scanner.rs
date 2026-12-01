use crate::models::InstalledApp;
use crate::AppState;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomScanDirEntry {
    pub path: String,
    pub exists: bool,
}

fn build_custom_scan_dir_entries(dirs: &[String]) -> Vec<CustomScanDirEntry> {
    dirs.iter()
        .map(|p| {
            let expanded = crate::installer::paths::expand_env_path(p);
            CustomScanDirEntry {
                path: p.clone(),
                exists: expanded.is_dir(),
            }
        })
        .collect()
}

pub(crate) fn list_custom_scan_dirs_inner(state: &AppState) -> crate::AppResult<Vec<CustomScanDirEntry>> {
    let raw = {
        let db = state.db()?;
        db.get_setting("custom_scan_dirs").ok().flatten()
    };
    let dirs: Vec<String> = raw
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default();
    Ok(build_custom_scan_dir_entries(&dirs))
}

pub(crate) fn save_custom_scan_dirs_inner(
    state: &AppState,
    dirs: Vec<String>,
) -> crate::AppResult<Vec<CustomScanDirEntry>> {
    let normalized = super::settings::validate_and_normalize_custom_scan_dirs(&dirs)
        .map_err(crate::AppError::new)?;
    let json = serde_json::to_string(&normalized).map_err(|e| crate::AppError::new(e.to_string()))?;
    {
        let db = state.db()?;
        db.set_setting("custom_scan_dirs", &json)?;
    }
    Ok(build_custom_scan_dir_entries(&normalized))
}

#[tauri::command]
pub fn list_custom_scan_dirs(state: State<'_, AppState>) -> crate::AppResult<Vec<CustomScanDirEntry>> {
    list_custom_scan_dirs_inner(&state)
}

#[tauri::command(rename_all = "camelCase")]
pub fn save_custom_scan_dirs(
    state: State<'_, AppState>,
    dirs: Vec<String>,
) -> crate::AppResult<Vec<CustomScanDirEntry>> {
    save_custom_scan_dirs_inner(&state, dirs)
}

fn resolve_scan_inputs(state: &AppState) -> (Option<std::path::PathBuf>, Vec<std::path::PathBuf>) {
    let (portable_raw, custom_raw) = match state.db() {
        Ok(db) => (
            db.get_setting("portable_dir").ok().flatten(),
            db.get_setting("custom_scan_dirs").ok().flatten(),
        ),
        Err(_) => (None, None),
    };
    let portable_dir = portable_raw
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(crate::installer::paths::expand_env_path)
        .unwrap_or_else(crate::installer::paths::default_portable_base_dir);
    let custom_dirs = custom_raw
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|s| crate::installer::paths::expand_env_path(&s))
        .filter(|p| p.is_dir())
        .collect();
    (Some(portable_dir), custom_dirs)
}

#[tauri::command]
pub async fn scan_and_match_local_apps(
    app_handle: AppHandle,
) -> crate::AppResult<Vec<crate::scanner::AppMatchResult>> {
    // 注册表枚举 + 逐应用文件系统探测是慢 IO（冷盘秒级）：命令体卸到 blocking
    // 线程池，避免同步命令冻结主线程（对照 settings.rs select_folder 同姿势）。
    let unmanaged = tokio::task::spawn_blocking(
        move || -> crate::AppResult<Vec<crate::scanner::AppMatchResult>> {
            let state = app_handle.state::<AppState>();
            let scan_start = std::time::Instant::now();
            let catalog_items = state.catalog.get_catalog_items();
            let installed_ids: Vec<String> = {
                let db = state.db()?;
                db.get_installed_apps()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|a| a.app_id)
                    .collect()
            };
            let (portable_dir, custom_dirs) = resolve_scan_inputs(&state);

            let outcome = crate::scanner::AppScanner::scan_unmanaged_with_sources(
                &catalog_items,
                installed_ids,
                portable_dir.as_deref(),
                &custom_dirs,
            );

            // 汇总一行 info：只记数量，不记路径/名称原文。
            let mut ev =
                crate::z_log::WideEvent::new("scanner", "scan done").with_started(scan_start);
            ev.field("scanned", outcome.scanned_count)
                .field("unmanaged", outcome.unmanaged.len());
            ev.info();

            Ok(outcome.unmanaged)
        },
    )
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))??;
    Ok(unmanaged)
}

fn normalize_import_method(raw: Option<&str>) -> String {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("npm") => "npm".to_string(),
        Some("pnpm") => "pnpm".to_string(),
        Some("yarn") => "yarn".to_string(),
        Some("bun") => "bun".to_string(),
        Some("portable_zip") => "portable_zip".to_string(),
        _ => "system_import".to_string(),
    }
}

fn default_node_pm_uninstall_cmd(method: &str, pkg: &str) -> String {
    match method {
        "pnpm" => format!("pnpm remove -g {pkg}"),
        "yarn" => format!("yarn global remove {pkg}"),
        "bun" => format!("bun remove -g {pkg}"),
        _ => format!("npm uninstall -g {pkg}"),
    }
}

fn normalize_node_pm_install_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let p = std::path::Path::new(trimmed);
    if p.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("package.json"))
    {
        if let Some(parent) = p.parent() {
            return parent.to_string_lossy().to_string();
        }
    }
    trimmed.to_string()
}

/// 预校验全部入站 `app_id` 并在未持有 SQLite 锁的前提下完成目录元数据查询与
/// 文件系统/注册表 `installed_at` 探测；任意 ID 非法立即中止，不产生部分写入。
fn prepare_import_records(
    apps: Vec<crate::scanner::ImportAppRequest>,
    now: i64,
    mut lookup_icon: impl FnMut(&str) -> (Option<String>, Option<String>),
    mut resolve_installed_at: impl FnMut(&str, &str, &str) -> Option<i64>,
) -> Result<Vec<InstalledApp>, String> {
    // 1. 全量前置校验：任一 ID 或 Node PM 包名非法直接拒绝整批，避免慢 IO 探测与部分落库。
    let mut validated: Vec<(String, String, Option<String>, crate::scanner::ImportAppRequest)> =
        Vec::with_capacity(apps.len());
    for req in apps {
        let app_id = super::require_app_id(&req.app_id)?;
        let install_method = normalize_import_method(req.install_method.as_deref());
        let validated_pkg = if matches!(
            install_method.as_str(),
            "npm" | "pnpm" | "yarn" | "bun"
        ) {
            let raw_pkg = req
                .package_name
                .as_deref()
                .ok_or_else(|| format!("{} 纳管导入缺少 package_name", app_id))?;
            Some(
                crate::scanner::node_pm::validate_npm_package_name(raw_pkg)?
                    .to_string(),
            )
        } else {
            None
        };
        validated.push((app_id, install_method, validated_pkg, req));
    }

    // 2. 锁外构造待写入记录（含慢 IO 的 installed_at 回溯）。
    let mut records = Vec::with_capacity(validated.len());
    for (app_id, install_method, validated_pkg, req) in validated {
        let (icon, icon_bg) = lookup_icon(&app_id);
        let raw_install_path = req.install_path.unwrap_or_default();
        let is_node_pm = validated_pkg.is_some();
        let install_path = if is_node_pm {
            normalize_node_pm_install_path(&raw_install_path)
        } else {
            raw_install_path
        };
        let installed_at = req
            .installed_at
            .or_else(|| {
                if is_node_pm {
                    crate::scanner::AppScanner::detect_path_installed_at(&install_path)
                } else {
                    resolve_installed_at(&req.app_name, &app_id, &install_path)
                }
            })
            .unwrap_or(now);

        let (asset_name, asset_sha256, uninstall_command) = match validated_pkg {
            Some(pkg) => {
                let uninst = req
                    .uninstall_command
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| default_node_pm_uninstall_cmd(&install_method, &pkg));
                (pkg, "package_manager_managed".to_string(), Some(uninst))
            }
            None if install_method == "portable_zip" => (
                "portable_detected".to_string(),
                "system_verified".to_string(),
                req.uninstall_command,
            ),
            None => (
                "system_detected".to_string(),
                "system_verified".to_string(),
                req.uninstall_command,
            ),
        };

        records.push(InstalledApp {
            app_id,
            app_name: req.app_name,
            version: req.version,
            installed_at,
            install_method,
            install_path,
            asset_name,
            asset_sha256,
            uninstall_command,
            icon,
            icon_bg,
        });
    }

    Ok(records)
}

/// 在单一 `IMMEDIATE` 事务内原子提交全部导入记录。
fn commit_imported_apps(
    db: &crate::db::Database,
    records: &[InstalledApp],
) -> rusqlite::Result<usize> {
    if records.is_empty() {
        return Ok(0);
    }
    db.with_immediate_transaction(|| {
        let mut count = 0usize;
        for installed in records {
            crate::installer::managed::record_installed(db, installed)?;
            count += 1;
        }
        Ok(count)
    })
}

#[tauri::command]
pub async fn import_matched_apps(
    app_handle: AppHandle,
    apps: Vec<crate::scanner::ImportAppRequest>,
) -> crate::AppResult<usize> {
    // 逐应用文件系统探测（installed_at 回溯）是慢 IO：与扫描同姿势卸 blocking 线程池，
    // 并在获取全局 SQLite 锁之前完成全部校验与探测，最后在单事务内原子落库。
    let imported_count = tokio::task::spawn_blocking(move || -> crate::AppResult<usize> {
        let state = app_handle.state::<AppState>();
        let now = crate::now_secs();

        let records = prepare_import_records(
            apps,
            now,
            |app_id| {
                state
                    .catalog
                    .get_catalog_item(app_id)
                    .map(|cat| (Some(cat.icon), Some(cat.icon_bg)))
                    .unwrap_or((None, None))
            },
            crate::scanner::AppScanner::resolve_app_installed_at,
        )?;

        let db = state.db()?;
        let imported_count = commit_imported_apps(&db, &records).map_err(|e| e.to_string())?;
        Ok(imported_count)
    })
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))??;
    Ok(imported_count)
}

#[cfg(test)]
mod import_matched_apps_tests {
    use super::{commit_imported_apps, prepare_import_records};
    use crate::db::Database;
    use crate::scanner::ImportAppRequest;

    fn sample_req(app_id: &str, app_name: &str, installed_at: Option<i64>) -> ImportAppRequest {
        ImportAppRequest {
            app_id: app_id.to_string(),
            app_name: app_name.to_string(),
            version: "1.0.0".to_string(),
            install_path: Some(r"C:\Apps\Sample\app.exe".to_string()),
            uninstall_command: None,
            installed_at,
            install_method: None,
            package_name: None,
        }
    }

    #[test]
    fn invalid_id_in_batch_fails_before_probing_and_leaves_db_untouched() {
        let db = Database::open_in_memory().unwrap();
        let mut probed = 0usize;
        let apps = vec![
            sample_req("Owner/ValidApp", "ValidApp", None),
            sample_req("not valid !!!", "BadApp", None),
        ];

        let err = prepare_import_records(
            apps,
            1_700_000_000,
            |_| (None, None),
            |_, _, _| {
                probed += 1;
                Some(1_600_000_000)
            },
        )
        .expect_err("invalid app_id must fail entire batch");

        assert!(!err.is_empty());
        assert_eq!(
            probed, 0,
            "ID validation must run before any filesystem/registry probing"
        );
        assert!(db.get_installed_apps().unwrap().is_empty());
    }

    #[test]
    fn commit_imported_apps_writes_all_rows_atomically() {
        let db = Database::open_in_memory().unwrap();
        let apps = vec![
            sample_req("Owner/AppOne", "AppOne", Some(1_650_000_000)),
            sample_req("Owner/AppTwo", "AppTwo", None),
        ];

        let mut probe_calls = Vec::new();
        let records = prepare_import_records(
            apps,
            1_700_000_000,
            |id| (Some(format!("icon:{id}")), Some("#111".to_string())),
            |name, id, path| {
                probe_calls.push((name.to_string(), id.to_string(), path.to_string()));
                Some(1_660_000_000)
            },
        )
        .unwrap();

        assert_eq!(records.len(), 2);
        assert_eq!(records[0].app_id, "owner/appone");
        assert_eq!(records[0].installed_at, 1_650_000_000);
        assert_eq!(records[1].app_id, "owner/apptwo");
        assert_eq!(records[1].installed_at, 1_660_000_000);
        assert_eq!(
            probe_calls.len(),
            1,
            "only apps missing installed_at should trigger probing"
        );

        let count = commit_imported_apps(&db, &records).unwrap();
        assert_eq!(count, 2);
        let stored = db.get_installed_apps().unwrap();
        assert_eq!(stored.len(), 2);
        assert!(stored.iter().any(|a| a.app_id == "owner/appone"));
        assert!(stored.iter().any(|a| a.app_id == "owner/apptwo"));
    }

    #[test]
    fn custom_scan_dirs_round_trip_and_exists_flags() {
        let state = crate::AppState {
            db: std::sync::Arc::new(std::sync::Mutex::new(
                Database::open_in_memory().unwrap(),
            )),
            catalog: crate::github::CatalogService::with_items(vec![]),
            mirror: std::sync::Mutex::new(crate::mirror::MirrorManager::new()),
            github_token: std::sync::Mutex::new(None),
            sync_lock: tokio::sync::Mutex::new(()),
            startup_catalog_synced: std::sync::atomic::AtomicBool::new(false),
        };
        let temp = tempfile::tempdir().unwrap();
        let present = temp.path().join("PresentTools");
        let missing = temp.path().join("MissingTools");
        std::fs::create_dir_all(&present).unwrap();

        let saved = super::save_custom_scan_dirs_inner(
            &state,
            vec![
                present.to_string_lossy().to_string(),
                missing.to_string_lossy().to_string(),
                present.to_string_lossy().to_string(),
            ],
        )
        .unwrap();
        assert_eq!(saved.len(), 2);
        assert!(saved[0].exists);
        assert!(!saved[1].exists);

        let listed = super::list_custom_scan_dirs_inner(&state).unwrap();
        assert_eq!(listed, saved);
    }

    #[test]
    fn prepare_import_records_persists_node_pm_and_portable_zip_metadata() {
        let apps = vec![
            ImportAppRequest {
                app_id: "openai/codex".to_string(),
                app_name: "Codex".to_string(),
                version: "0.9.0".to_string(),
                install_path: Some(r"D:\nodejs\node_modules\@openai\codex".to_string()),
                uninstall_command: None,
                installed_at: Some(1_700_000_001),
                install_method: Some("npm".to_string()),
                package_name: Some("@openai/codex".to_string()),
            },
            ImportAppRequest {
                app_id: "anomalyco/opencode".to_string(),
                app_name: "OpenCode".to_string(),
                version: "1.0.0".to_string(),
                install_path: Some(r"C:\Apps\anomalyco-opencode\OpenCode.exe".to_string()),
                uninstall_command: None,
                installed_at: Some(1_700_000_002),
                install_method: Some("portable_zip".to_string()),
                package_name: None,
            },
            ImportAppRequest {
                app_id: "videolan/vlc".to_string(),
                app_name: "VLC".to_string(),
                version: "3.0.21".to_string(),
                install_path: Some(r"D:\PortableApps\VLC".to_string()),
                uninstall_command: None,
                installed_at: Some(1_700_000_003),
                install_method: Some("unknown_evil_method".to_string()),
                package_name: None,
            },
        ];

        let records = prepare_import_records(apps, 1_700_000_000, |_| (None, None), |_, _, _| None)
            .expect("valid import requests should succeed");
        assert_eq!(records[0].install_method, "npm");
        assert_eq!(records[0].asset_name, "@openai/codex");
        assert_eq!(records[0].asset_sha256, "package_manager_managed");
        assert_eq!(
            records[0].uninstall_command.as_deref(),
            Some("npm uninstall -g @openai/codex")
        );

        assert_eq!(records[1].install_method, "portable_zip");
        assert_eq!(records[1].asset_name, "portable_detected");

        assert_eq!(records[2].install_method, "system_import");
        assert_eq!(records[2].asset_name, "system_detected");

        let invalid_pkg = vec![ImportAppRequest {
            app_id: "openai/codex".to_string(),
            app_name: "Codex".to_string(),
            version: "0.9.0".to_string(),
            install_path: Some(r"D:\nodejs\node_modules\codex".to_string()),
            uninstall_command: None,
            installed_at: Some(1_700_000_001),
            install_method: Some("npm".to_string()),
            package_name: Some("bad; rm -rf /".to_string()),
        }];
        assert!(
            prepare_import_records(invalid_pkg, 1_700_000_000, |_| (None, None), |_, _, _| None)
                .is_err()
        );
    }
}
