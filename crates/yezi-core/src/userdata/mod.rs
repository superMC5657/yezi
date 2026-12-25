//! 用户数据备份：收藏、关注与白名单设置原子合入，草稿在主事务提交后逐条恢复。
//! 已装应用只随备份导出，导入时忽略。

#[cfg(test)]
mod tests;

use crate::models::InstalledApp;
use crate::services::settings::{
    legacy_catalog_sources, parse_catalog_sources, save_catalog_sources_in_tx,
    stored_catalog_extras, CATALOG_SOURCES, LEGACY_CATALOG_SOURCE,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// 允许导出与导入的设置项白名单（刻意排除 `github_token` 等凭据及 `ui_prefs` 界面状态以防跨设备泄露或污染）。
pub const IMPORT_SETTINGS_ALLOWLIST: &[&str] = &[
    "theme",
    "language",
    "ui_scale",
    "font_size",
    "portable_dir",
    "shared_dir",
    "download_dir",
    "custom_scan_dirs",
    "active_mirror",
    "launch_on_startup",
    "update_frequency",
    "detail_cache_ttl_minutes",
    CATALOG_SOURCES,
    "watch_notify_frequency",
    "show_custom",
    "showCustom",
];

#[derive(Debug, Serialize, Deserialize)]
struct BackupCustomAppItem {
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
    custom_apps: Vec<BackupCustomAppItem>,
    /// 本机安装记录，保留安装路径、卸载命令等原始字段。路径只对本机有效，导入时忽略。
    #[serde(skip_serializing_if = "Vec::is_empty")]
    installed_apps: Vec<InstalledApp>,
}

/// 组装用户数据备份 JSON（`version: 1`）：仅包含收藏、关注、白名单设置项、未归档自维护条目
/// 与调用方查得的已装应用；`github_token` / OAuth 凭据与独立 `ui_prefs` 键空间绝不写入备份。
pub(crate) fn build_backup(
    db: &crate::db::Database,
    installed_apps: Vec<InstalledApp>,
) -> Result<BuiltBackup, String> {
    let favorites = db.get_favorites().map_err(|e| e.to_string())?;
    let watched: Vec<String> = db
        .get_watched_apps()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|w| w.app_id)
        .collect();
    let mut settings = BTreeMap::new();
    for &key in IMPORT_SETTINGS_ALLOWLIST {
        let value = if key == CATALOG_SOURCES {
            let sources = stored_catalog_extras(db)
                .map_err(|e| e.to_string())?
                .ok_or("额外收录清单损坏，请先在设置中重置")?;
            Some(serde_json::to_string(&sources).map_err(|e| e.to_string())?)
        } else {
            db.get_setting(key).map_err(|e| e.to_string())?
        };
        if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
            settings.insert(key.to_string(), value);
        }
    }
    let custom_apps: Vec<BackupCustomAppItem> = db
        .list_custom_apps(false)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|entry| BackupCustomAppItem {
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
        installed_apps,
    };
    Ok(BuiltBackup {
        installed: payload.installed_apps.len(),
        favorites: payload.favorites.len(),
        watched: payload.watched.len(),
        json: serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?,
    })
}

pub(crate) struct BuiltBackup {
    pub json: String,
    pub installed: usize,
    pub favorites: usize,
    pub watched: usize,
}

#[cfg(test)]
pub(crate) fn build_user_data_backup(db: &crate::db::Database) -> Result<String, String> {
    build_backup(db, Vec::new()).map(|backup| backup.json)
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
    #[serde(default = "empty_custom_apps")]
    custom_apps: serde_json::Value,
}

fn empty_custom_apps() -> serde_json::Value {
    serde_json::Value::Array(Vec::new())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportPlan {
    pub favorites: Vec<String>,
    pub watched: Vec<String>,
    pub settings: Vec<(String, String)>,
}

/// 导入事务提交后需同步到运行期状态的副作用项。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ImportSideEffects {
    pub previous_shared_dir: Option<std::path::PathBuf>,
    pub catalog_changed: bool,
    pub active_mirror: Option<String>,
    pub launch_on_startup: Option<bool>,
    pub custom_apps: Vec<serde_json::Value>,
}

/// 解析并清洗导入 JSON：版本必须为 1；非法或无法归一的 ID 与非白名单
/// 设置项直接丢弃；`settings` 值统一转字符串。
pub fn parse_import_payload(json: &str) -> Result<ImportPlan, String> {
    let ParsedBackup {
        mut plan, sources, ..
    } = parse_backup(json)?;
    if let Some(list) = sources {
        plan.settings.push((
            CATALOG_SOURCES.to_string(),
            serde_json::to_string(&list).map_err(|e| e.to_string())?,
        ));
    }
    Ok(plan)
}

struct ParsedBackup {
    plan: ImportPlan,
    custom_apps: serde_json::Value,
    sources: Option<Vec<String>>,
}

fn parse_backup(json: &str) -> Result<ParsedBackup, String> {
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
    let sources = if let Some(list) = payload.settings.get(CATALOG_SOURCES) {
        Some(parse_catalog_sources(
            list.as_str().ok_or("收录清单源设置必须是字符串")?,
        )?)
    } else if let Some(legacy) = payload.settings.get(LEGACY_CATALOG_SOURCE) {
        let extras = legacy_catalog_sources(legacy.as_str().ok_or("旧版收录清单源必须是字符串")?)?;
        (!extras.is_empty()).then_some(extras)
    } else {
        None
    };
    for (k, v) in &payload.settings {
        if k == CATALOG_SOURCES || !IMPORT_SETTINGS_ALLOWLIST.contains(&k.as_str()) {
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

    let plan = ImportPlan {
        favorites: clean_ids(&payload.favorites),
        watched: clean_ids(&payload.watched),
        settings,
    };
    Ok(ParsedBackup {
        plan,
        custom_apps: payload.custom_apps,
        sources,
    })
}

/// 解析、校验并在单事务内合并导入用户备份数据（fail-fast，任一设置项校验失败或写入失败整体回滚），
/// 同时返回提交后的运行期副作用（目录刷新、镜像切换与开机自启）。
pub(crate) fn import_backup_with_effects(
    db: &crate::db::Database,
    catalog: &crate::github::CatalogService,
    json: &str,
) -> Result<(crate::models::ImportUserDataResult, ImportSideEffects), String> {
    let ParsedBackup {
        plan,
        custom_apps,
        sources,
    } = parse_backup(json)?;
    for (key, value) in &plan.settings {
        crate::services::settings::validate_setting_value(key, value)?;
    }

    let mut effects = ImportSideEffects::default();
    let (mut result, projection) = db
        .with_immediate_transaction(|| {
            let mut favorites_added = 0usize;
            let mut watched_added = 0usize;
            let mut settings_applied = 0usize;

            for id in &plan.favorites {
                if db.add_favorite(id, catalog.is_cataloged(id))? {
                    favorites_added += 1;
                }
            }
            for id in &plan.watched {
                if db.watch_app(id, catalog.is_cataloged(id))? {
                    watched_added += 1;
                }
            }
            for (key, value) in &plan.settings {
                let normalized = if key == "active_mirror" {
                    crate::services::settings::canonical_mirror_setting(value).to_string()
                } else {
                    crate::db::normalize_setting_value(key, value)
                };
                if let Some(old) = crate::services::settings::store_setting(db, key, &normalized)? {
                    effects.previous_shared_dir = Some(old);
                }
                if key == "active_mirror" {
                    effects.active_mirror = Some(normalized);
                } else if key == "launch_on_startup" {
                    effects.launch_on_startup = Some(normalized == "true" || normalized == "1");
                }
                settings_applied += 1;
            }

            let projection = if let Some(list) = &sources {
                settings_applied += 1;
                Some(save_catalog_sources_in_tx(catalog, db, list)?)
            } else {
                None
            };

            let result = crate::models::ImportUserDataResult {
                favorites_added,
                watched_added,
                settings_applied,
                ..Default::default()
            };
            Ok((result, projection))
        })
        .map_err(|e| e.to_string())?;
    if let Some(projection) = projection {
        catalog.publish_projection(projection);
        effects.catalog_changed = true;
    }
    match custom_apps {
        serde_json::Value::Array(entries) => effects.custom_apps = entries,
        _ => result.custom_apps_invalid = true,
    }
    Ok((result, effects))
}

/// v1 外层 id 是非空标记，写入键与校验均由 item 决定。
pub(crate) fn parse_backup_draft(
    entry: serde_json::Value,
) -> Option<crate::github::models::CatalogItem> {
    // serde 也接受按字段顺序排列的数组，v1 只接受对象。
    if !entry.get("item")?.is_object() {
        return None;
    }
    let draft = serde_json::from_value::<BackupCustomAppItem>(entry).ok()?;
    (!draft.id.trim().is_empty()).then_some(draft.item)
}
