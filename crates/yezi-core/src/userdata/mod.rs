//! 用户数据备份导入：校验、允许合入白名单与单事务 SQLite 合入。

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// 允许导出与导入的设置项白名单（刻意排除 `github_token` 等凭据及 `ui_prefs` 界面状态以防跨设备泄露或污染）。
pub const IMPORT_SETTINGS_ALLOWLIST: &[&str] = &[
    "theme",
    "language",
    "ui_scale",
    "font_size",
    "portable_dir",
    "download_dir",
    "custom_scan_dirs",
    "active_mirror",
    "launch_on_startup",
    "update_frequency",
    "detail_cache_ttl_minutes",
    "catalog_source_url",
    "watch_notify_frequency",
    "show_custom",
    "showCustom",
];

#[derive(Debug, Serialize)]
struct ExportCustomAppItem {
    id: String,
    item: crate::github::models::CatalogItem,
}

#[derive(Debug, Serialize)]
struct ExportBackupPayload {
    version: i32,
    favorites: Vec<String>,
    watched: Vec<String>,
    settings: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    custom_apps: Vec<ExportCustomAppItem>,
}

/// 组装用户数据备份 JSON（`version: 1`）：仅包含收藏、关注、白名单设置项与未归档自维护条目；
/// `github_token` / OAuth 凭据与独立 `ui_prefs` 键空间绝不写入备份。
pub fn build_user_data_backup(db: &crate::db::Database) -> Result<String, String> {
    let favorites = db.get_favorites().map_err(|e| e.to_string())?;
    let watched: Vec<String> = db
        .get_watched_apps()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|w| w.app_id)
        .collect();
    let all_settings = db.get_all_settings().map_err(|e| e.to_string())?;
    let mut settings = BTreeMap::new();
    for (k, v) in all_settings {
        if IMPORT_SETTINGS_ALLOWLIST.contains(&k.as_str()) && !v.trim().is_empty() {
            settings.insert(k, v);
        }
    }
    let custom_apps: Vec<ExportCustomAppItem> = db
        .list_custom_apps(false)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|entry| ExportCustomAppItem {
            id: entry.id,
            item: entry.item,
        })
        .collect();

    let payload = ExportBackupPayload {
        version: 1,
        favorites,
        watched,
        settings,
        custom_apps,
    };
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}

/// 校验应用 ID 形态（纯函数）：非空、仅含常规仓库坐标字符。
/// 接受 `owner/repo`、`gh:owner/repo`、`cb:owner/repo` 等收录库 ID 形态。
pub fn validate_app_id(app_id: &str) -> bool {
    let id = app_id.trim();
    if id.is_empty() || id.len() > 200 {
        return false;
    }
    if id.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if !id
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '/' | ':' | '.' | '-' | '_' | '+'))
    {
        return false;
    }
    id.chars().any(|c| c.is_alphanumeric())
}

#[derive(Debug, Clone, Deserialize)]
struct ImportPayload {
    version: i32,
    #[serde(default)]
    favorites: Vec<serde_json::Value>,
    #[serde(default)]
    watched: Vec<serde_json::Value>,
    #[serde(default)]
    settings: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportPlan {
    pub favorites: Vec<String>,
    pub watched: Vec<String>,
    pub settings: Vec<(String, String)>,
}

/// 导入后需在 DB 锁外同步到运行期状态的副作用项。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ImportSideEffects {
    pub active_mirror: Option<String>,
    pub launch_on_startup: Option<bool>,
}

/// 解析并清洗导入 JSON（纯函数）：版本必须为 1；非法或无法归一的 ID 与非白名单
/// 设置项直接丢弃；`settings` 值统一转字符串。
pub fn parse_import_payload(json: &str) -> Result<ImportPlan, String> {
    let payload: ImportPayload =
        serde_json::from_str(json).map_err(|e| format!("导入数据不是有效的 JSON: {}", e))?;
    if payload.version != 1 {
        return Err(format!(
            "不支持的导入数据版本: {}（仅支持 version 1）",
            payload.version
        ));
    }

    let clean_ids = |vals: &[serde_json::Value]| -> Vec<String> {
        let mut out = Vec::new();
        for v in vals {
            if let Some(s) = v.as_str() {
                let t = s.trim();
                if validate_app_id(t) {
                    if let Some(canon) = crate::forge::canonical_app_id(t) {
                        if !out.contains(&canon) {
                            out.push(canon);
                        }
                    }
                }
            }
        }
        out
    };

    let mut settings = Vec::new();
    for (k, v) in &payload.settings {
        if !IMPORT_SETTINGS_ALLOWLIST.contains(&k.as_str()) {
            continue;
        }
        let s = match v {
            serde_json::Value::String(s) => s.trim().to_string(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            _ => continue,
        };
        if !s.is_empty() {
            settings.push((k.clone(), s));
        }
    }

    Ok(ImportPlan {
        favorites: clean_ids(&payload.favorites),
        watched: clean_ids(&payload.watched),
        settings,
    })
}

/// 解析、校验并在单事务内合并导入用户备份数据（fail-fast，任一设置项校验失败或写入失败整体回滚），
/// 同时返回需在锁外同步的运行期副作用（镜像切换与开机自启）。
pub(crate) fn import_backup_with_effects(
    db: &crate::db::Database,
    is_cataloged: impl Fn(&str) -> bool,
    json: &str,
) -> Result<(crate::models::ImportUserDataResult, ImportSideEffects), String> {
    let plan = parse_import_payload(json)?;
    for (key, value) in &plan.settings {
        crate::services::settings::validate_setting_value(key, value)?;
    }

    let mut effects = ImportSideEffects::default();
    let result = db
        .with_immediate_transaction(|| {
            let mut favorites_added = 0usize;
            let mut watched_added = 0usize;
            let mut settings_applied = 0usize;

            for id in &plan.favorites {
                if db.add_favorite(id, is_cataloged(id))? {
                    favorites_added += 1;
                }
            }
            for id in &plan.watched {
                if db.watch_app(id, is_cataloged(id))? {
                    watched_added += 1;
                }
            }
            for (key, value) in &plan.settings {
                let normalized = crate::db::normalize_setting_value(key, value);
                db.set_setting(key, &normalized)?;
                if key == "active_mirror" {
                    effects.active_mirror = Some(normalized);
                } else if key == "launch_on_startup" {
                    effects.launch_on_startup = Some(normalized == "true" || normalized == "1");
                }
                settings_applied += 1;
            }

            Ok(crate::models::ImportUserDataResult {
                favorites_added,
                watched_added,
                settings_applied,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok((result, effects))
}
