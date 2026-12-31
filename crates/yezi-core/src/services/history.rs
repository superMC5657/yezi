#[cfg(yezi_desktop)]
use crate::models::ImportUserDataResult;
use crate::models::{
    AppSummary, FavoriteEntry, WatchDismissedEntry, WatchUpdatedPayload, WatchedApp,
};
use crate::AppState;
#[cfg(yezi_desktop)]
use std::sync::Arc;

pub fn get_favorites(state: &AppState) -> crate::AppResult<Vec<String>> {
    let db = state.db()?;
    Ok(db.get_favorites()?)
}

/// 收藏条目列表（含收录标记），与 `get_favorites` 同序。
pub fn get_favorite_entries(state: &AppState) -> crate::AppResult<Vec<FavoriteEntry>> {
    let db = state.db()?;
    Ok(db.get_favorite_entries()?)
}

/// 新增收藏；已存在时不删除、不改写，也不发送收藏变化事件。
pub fn add_favorite(state: &AppState, app_id: &str) -> crate::AppResult<bool> {
    let app_id = super::require_app_id(app_id)?;
    let flag = state.catalog.is_cataloged(&app_id);
    let added = state.db()?.add_favorite(&app_id, flag)?;
    if added {
        state.notify_affinity_updated();
    }
    Ok(added)
}

pub fn toggle_favorite(state: &AppState, app_id: String) -> crate::AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    let flag = state.catalog.is_cataloged(&app_id);
    let added = state.db()?.toggle_favorite(&app_id, flag)?;
    state.notify_affinity_updated();
    Ok(added)
}

pub fn record_search_query(state: &AppState, query: String) -> crate::AppResult<()> {
    let db = state.db()?;
    Ok(db.record_search_query(&query)?)
}

pub fn get_search_history(state: &AppState) -> crate::AppResult<Vec<String>> {
    let db = state.db()?;
    Ok(db.get_search_history()?)
}

pub fn clear_search_history(state: &AppState) -> crate::AppResult<()> {
    let db = state.db()?;
    Ok(db.clear_search_history()?)
}

pub fn remove_search_query(state: &AppState, query: String) -> crate::AppResult<()> {
    let db = state.db()?;
    Ok(db.remove_search_query(&query)?)
}

pub fn record_app_view(state: &AppState, app_id: String) -> crate::AppResult<()> {
    let app_id = super::require_app_id(&app_id)?;
    let db = state.db()?;
    Ok(db.record_app_view(&app_id)?)
}

/// 最近浏览响应条目：在 `AppSummary` 基础上透出最近一次浏览时间戳（供前端展示遮罩比较）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct RecentlyViewedApp {
    #[serde(flatten)]
    pub summary: AppSummary,
    pub viewed_at: i64,
}

/// 最近浏览：短锁内读浏览记录与本地详情并规划确认图标，释放锁后读图标文件并编码。
/// 固定按上限返回，界面按平台筛选后再截到 `limits.recent_view_display_limit`。
pub async fn get_recently_viewed_apps(
    state: &AppState,
) -> crate::AppResult<Vec<RecentlyViewedApp>> {
    Ok(crate::repositories::card_hydrator::recently_viewed(
        state,
        crate::config::RECENT_VIEW_DISPLAY_MAX,
    )
    .await?
    .into_iter()
    .map(|(summary, viewed_at)| RecentlyViewedApp { summary, viewed_at })
    .collect())
}

pub fn watch_app(state: &AppState, app_id: String) -> crate::AppResult<bool> {
    let id = super::require_app_id(&app_id)?;
    let flag = state.catalog.is_cataloged(&id);
    let changed = state.db()?.watch_app(&id, flag)?;
    if changed {
        state.notify_affinity_updated();
    }
    Ok(changed)
}

pub fn unwatch_app(state: &AppState, app_id: String) -> crate::AppResult<bool> {
    let id = super::require_app_id(&app_id)?;
    let changed = state.db()?.unwatch_app(&id)?;
    if changed {
        state.notify_affinity_updated();
    }
    Ok(changed)
}

pub fn get_watched_apps(state: &AppState) -> crate::AppResult<Vec<WatchedApp>> {
    let db = state.db()?;
    Ok(db.get_watched_apps()?)
}

/// 待处理的关注提醒（持久化，重启后可读回）；实时提醒仍经 `CoreEvent::WatchUpdated` 推送。
pub fn get_watch_notifications(state: &AppState) -> crate::AppResult<Vec<WatchUpdatedPayload>> {
    let db = state.db()?;
    Ok(db.get_pending_watch_notifications()?)
}

pub fn dismiss_watch_notification(state: &AppState, app_id: String) -> crate::AppResult<bool> {
    dismiss_watch_notification_if_version(state, app_id, None)
}

pub fn dismiss_watch_notification_if_version(
    state: &AppState,
    app_id: String,
    expected_version: Option<&str>,
) -> crate::AppResult<bool> {
    let id = super::require_app_id(&app_id)?;
    let db = state.db()?;
    Ok(db.dismiss_watch_notification_if_version(&id, expected_version)?)
}

/// 已确认的关注提醒，供规则管理列出与恢复。
pub fn get_dismissed_watch_notifications(
    state: &AppState,
) -> crate::AppResult<Vec<WatchDismissedEntry>> {
    let db = state.db()?;
    Ok(db.get_dismissed_watch_notifications()?)
}

pub fn restore_watch_notification(state: &AppState, app_id: String) -> crate::AppResult<bool> {
    let id = super::require_app_id(&app_id)?;
    let db = state.db()?;
    Ok(db.restore_watch_notification(&id)?)
}

/// 校验导出预设文件名（纯函数）：仅允许单层 `.json` 文件名，拒绝路径分隔符、父目录引用与空值。
#[cfg(yezi_desktop)]
pub fn validate_export_file_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("导出文件名无效".to_string());
    }
    if !trimmed.ends_with(".json") {
        return Err("仅支持导出 .json 文件".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("导出文件名包含非法字符".to_string());
    }
    if trimmed.starts_with('.') || trimmed.contains("..") {
        return Err("导出文件名不能包含相对路径段".to_string());
    }
    Ok(trimmed.to_string())
}

#[cfg(yezi_desktop)]
fn write_export_json(out_path: &std::path::Path, content: &str) -> Result<String, String> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(out_path, content.as_bytes()).map_err(|e| e.to_string())?;
    Ok(out_path.to_string_lossy().to_string())
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg(yezi_desktop)]
pub struct BackupExport {
    #[serde(serialize_with = "serialize_display_path")]
    pub path: std::path::PathBuf,
    pub installed: usize,
    pub favorites: usize,
    pub watched: usize,
}

#[cfg(yezi_desktop)]
fn serialize_display_path<S: serde::Serializer>(
    path: &std::path::Path,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&path.to_string_lossy())
}

/// 组装并导出用户数据备份 JSON 至 `out_path`（含已装应用、收藏、关注、白名单设置与未归档自维护条目；
/// 显式排除 `github_token` 等凭据与独立 `ui_prefs` 键空间）。
/// 任一部分读取失败都不写文件，避免留下缺项的备份。
#[cfg(yezi_desktop)]
pub async fn export_backup_to(
    state: &Arc<AppState>,
    out_path: &std::path::Path,
) -> crate::AppResult<BackupExport> {
    if out_path.as_os_str().is_empty() || out_path.to_string_lossy().trim().is_empty() {
        return Err(crate::AppError::invalid_input("导出文件路径为空"));
    }
    let installed = super::get_installed_apps(state).await?;
    let state = Arc::clone(state);
    let path = out_path.to_path_buf();
    crate::installer::run_blocking(move || {
        let backup = {
            let db = state.db()?;
            crate::userdata::build_backup(&db, installed)?
        };
        write_export_json(&path, &backup.json).map_err(crate::AppError::new)?;
        Ok(BackupExport {
            path,
            installed: backup.installed,
            favorites: backup.favorites,
            watched: backup.watched,
        })
    })
    .await?
}

// 手动跨设备同步：导入侧（导出见 `export_backup_to`）

/// 合并式导入收藏、关注与白名单设置；主事务成功后按备份顺序逐条暂存草稿。
#[cfg(yezi_desktop)]
pub(crate) fn import_user_data_inner(
    state: &AppState,
    json: &str,
    apply_os_startup: bool,
) -> crate::AppResult<ImportUserDataResult> {
    // 与单项保存同序加锁：提交和切换之间不能插入另一笔镜像写入。
    let (mut result, effects) = {
        let mut mirror = state.mirror.lock().map_err(|e| e.to_string())?;
        let db = state.db()?;
        let (result, effects) =
            crate::userdata::import_backup_with_effects(&db, &state.catalog, json)?;
        if let Some(old) = &effects.previous_shared_dir {
            state.shared_scan_roots.remember(old);
        }
        drop(db);
        if let Some(mirror_id) = effects.active_mirror.as_deref() {
            mirror.set_active_mirror(mirror_id);
        }
        (result, effects)
    };
    if effects.catalog_changed {
        state.events.emit(crate::events::CoreEvent::CatalogSynced);
    }
    if apply_os_startup {
        if let Some(enabled) = effects.launch_on_startup {
            crate::services::settings::sync_launch_on_startup_for_channel(enabled, state.channel);
        }
    }
    if result.favorites_added > 0 || result.watched_added > 0 {
        state.notify_affinity_updated();
    }
    // save_custom_app 会自行加锁，并同步本地收录状态。
    for entry in effects.custom_apps {
        let Some(item) = crate::userdata::parse_backup_draft(entry) else {
            result.custom_apps_skipped += 1;
            continue;
        };
        match super::save_custom_app(state, item) {
            Ok(_) => result.custom_apps_restored += 1,
            Err(crate::AppError::InvalidInput(_)) => result.custom_apps_skipped += 1,
            Err(_) => result.custom_apps_failed += 1,
        }
    }
    let mut ev = crate::z_log::WideEvent::new("app", "userdata import");
    ev.field("favorites", result.favorites_added)
        .field("watched", result.watched_added)
        .field("settings", result.settings_applied)
        .field("custom_apps_restored", result.custom_apps_restored)
        .field("custom_apps_skipped", result.custom_apps_skipped)
        .field("custom_apps_failed", result.custom_apps_failed)
        .field("custom_apps_invalid", result.custom_apps_invalid);
    ev.info();
    Ok(result)
}

#[cfg(yezi_desktop)]
pub fn import_user_data(state: &AppState, json: String) -> crate::AppResult<ImportUserDataResult> {
    import_user_data_inner(state, &json, true)
}

#[cfg(all(test, yezi_desktop))]
mod export_file_tests {
    use super::{validate_export_file_name, write_export_json};

    #[test]
    fn accepts_valid_json_file_names() {
        assert_eq!(
            validate_export_file_name("yezi-backup-20261113-120000.json").unwrap(),
            "yezi-backup-20261113-120000.json"
        );
    }

    #[test]
    fn write_export_json_creates_parent_and_writes_payload() {
        let dir = std::env::temp_dir().join(format!(
            "yezi-export-test-{}-{}",
            std::process::id(),
            crate::now_secs()
        ));
        let target = dir.join("nested").join("backup.json");
        let saved = write_export_json(&target, "{\"version\":1}").unwrap();
        assert_eq!(saved, target.to_string_lossy());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{\"version\":1}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_traversal_separators_and_non_json() {
        for bad in [
            "",
            "   ",
            "../secret.json",
            "sub/file.json",
            "sub\\file.json",
            ".hidden.json",
            "a..b.json",
            "backup.txt",
            "backup.json.exe",
        ] {
            assert!(
                validate_export_file_name(bad).is_err(),
                "should reject invalid export filename: {:?}",
                bad
            );
        }
    }

    #[test]
    fn concurrent_import_and_setting_save_agree_on_the_last_committed_route() {
        let state = crate::AppState::test_with(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::with_items(vec![]),
        );
        let json = r#"{"version":1,"settings":{"active_mirror":"ghproxy"}}"#;
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                for _ in 0..12 {
                    super::import_user_data_inner(&state, json, false).unwrap();
                }
            });
            start.wait();
            for _ in 0..12 {
                crate::services::settings::save_setting_inner(
                    &state,
                    "active_mirror",
                    "https://chosen.example.org",
                )
                .unwrap();
            }
        });
        let saved = state
            .db()
            .unwrap()
            .get_setting("active_mirror")
            .unwrap()
            .unwrap();
        assert!(saved.starts_with("https://"));
        assert_eq!(
            state.mirror.lock().unwrap().active_mirror_prefix(),
            Some(saved)
        );
    }

    #[test]
    fn import_user_data_syncs_in_memory_mirror() {
        let state = crate::AppState::test_with(
            crate::db::Database::open_in_memory().unwrap(),
            crate::github::CatalogService::with_items(vec![]),
        );
        let json = r#"{"version":1,"settings":{"active_mirror":"https://mirror.example.com"}}"#;
        let res = super::import_user_data_inner(&state, json, false).unwrap();
        assert_eq!(res.settings_applied, 1);
        assert_eq!(
            state
                .mirror
                .lock()
                .unwrap()
                .active_mirror_prefix()
                .as_deref(),
            Some("https://mirror.example.com")
        );
    }
}
