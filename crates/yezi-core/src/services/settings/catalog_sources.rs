use crate::{db::Database, AppResult};
use std::collections::HashSet;
use std::sync::LazyLock;
use yezi_model::path_utils::is_windows_network_path;

pub(crate) const CATALOG_SOURCES: &str = "catalog_source_urls";
pub(crate) const LEGACY_CATALOG_SOURCE: &str = "catalog_source_url";
const MAX_SOURCES: usize = 32;
const MAX_URL_BYTES: usize = 4096;
const MAX_LIST_BYTES: usize = 64 * 1024;

pub(crate) fn is_document(value: &str) -> bool {
    value.strip_prefix("document:").is_some_and(|key| {
        key.len() == 64
            && key
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

fn drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

/// 空值由配置层表示禁用，不能作为一条独立的清单源。错误消息不回显可能包含凭据的输入。
pub(crate) fn validate_catalog_source_url(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_URL_BYTES || value.chars().any(char::is_control) {
        return Err("收录清单源不能为空、包含控制字符或超过 4096 字节".into());
    }
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let invalid = || "收录清单源不是有效的 HTTP(S) 地址".to_string();
        let (_, after_scheme) = value.split_once("://").ok_or_else(invalid)?;
        let authority = after_scheme
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default();
        if authority.is_empty()
            || authority.ends_with(':')
            || value.contains('\\')
            || value.contains(char::is_whitespace)
            || value.split('%').skip(1).any(|part| {
                !part
                    .as_bytes()
                    .get(..2)
                    .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            })
        {
            return Err(invalid());
        }
        let url = reqwest::Url::parse(value).map_err(|_| invalid())?;
        if authority.contains('@') || !url.username().is_empty() || url.password().is_some() {
            return Err("收录清单源不应携带用户凭据".into());
        }
        if !url.has_host() {
            return Err(invalid());
        }
        return Ok(());
    }

    if cfg!(any(
        target_os = "android",
        test,
        feature = "test-isolated-config"
    )) && is_document(value)
    {
        return Ok(());
    }
    if cfg!(target_os = "android") {
        return Err("请通过系统文档选择器添加本地清单".into());
    }
    let local = if lower.starts_with("file://") {
        let path = &value["file://".len()..];
        if !path.starts_with('/') && !drive_path(path) {
            return Err("file:// 仅支持本地绝对路径".into());
        }
        path
    } else {
        if (value.contains(':') && !drive_path(value))
            || lower.starts_with("http//")
            || lower.starts_with("https//")
        {
            return Err("收录清单源只支持 HTTP(S) 和本地文件".into());
        }
        value
    };
    // UNC 读取会触发 SMB/NTLM 外泄。拒绝斜杠混用以及转义后的网络路径。
    if is_windows_network_path(local)
        || urlencoding::decode(local).is_ok_and(|s| is_windows_network_path(&s))
    {
        return Err("收录清单源不支持网络路径".into());
    }
    Ok(())
}

pub(crate) fn normalized_catalog_source_url(value: &str) -> Result<String, String> {
    validate_catalog_source_url(value)?;
    let mut value = value.trim().to_owned();
    if !drive_path(&value) {
        if let Some(end) = value.find("://") {
            value[..end].make_ascii_lowercase();
        }
    }
    Ok(value)
}

// 比较实际请求地址；忽略 HTTP 片段，保留路径和查询串的大小写。
fn source_key(value: &str) -> String {
    if value.starts_with("https://") || value.starts_with("http://") {
        if let Ok(mut url) = reqwest::Url::parse(value) {
            url.set_fragment(None);
            return url.to_string();
        }
    }
    let path = value.strip_prefix("file://").unwrap_or(value);
    let path = path
        .strip_prefix('/')
        .filter(|s| drive_path(s))
        .unwrap_or(path);
    if drive_path(path) {
        path.replace('\\', "/").to_ascii_lowercase()
    } else {
        path.to_string()
    }
}

fn reserved_source(key: &str) -> bool {
    static RESERVED: LazyLock<Vec<String>> = LazyLock::new(|| {
        let compiled = crate::config::ProjectConfig::default();
        let active = crate::config::get_project_config();
        let builtin = crate::config::CatalogConfig::default();
        [
            &compiled.catalog.default_source_url,
            &active.catalog.default_source_url,
            &builtin.default_source_url,
        ]
        .into_iter()
        .filter_map(|s| normalized_catalog_source_url(s).ok())
        .map(|s| source_key(&s))
        .collect()
    });
    RESERVED.iter().any(|s| s == key)
}

fn parse_sources(json: &str, stored: bool) -> Result<Vec<String>, String> {
    if json.len() > MAX_LIST_BYTES {
        return Err("收录清单源设置不能超过 64 KiB".into());
    }
    let raw: Vec<String> =
        serde_json::from_str(json).map_err(|_| "收录清单源必须为 JSON 字符串数组")?;
    if raw.len() > MAX_SOURCES {
        return Err(format!("最多添加 {MAX_SOURCES} 条收录清单源"));
    }
    let mut seen = HashSet::new();
    let mut extras = Vec::with_capacity(raw.len());
    for value in raw {
        let source = normalized_catalog_source_url(&value)?;
        let key = source_key(&source);
        if reserved_source(&key) {
            // TOML 可在两次启动之间变更；已落库的额外源可能已成为默认源。
            if stored {
                continue;
            }
            return Err("不能重复添加默认收录清单源".into());
        }
        if !seen.insert(key) {
            return Err("收录清单源不能重复".into());
        }
        extras.push(source);
    }
    Ok(extras)
}

pub(crate) fn parse_catalog_sources(json: &str) -> Result<Vec<String>, String> {
    parse_sources(json, false)
}

pub(crate) fn legacy_catalog_sources(value: &str) -> Result<Vec<String>, String> {
    if value.trim().is_empty() || value.trim() == "default" {
        return Ok(Vec::new());
    }
    let source = normalized_catalog_source_url(value)?;
    if reserved_source(&source_key(&source)) {
        Ok(Vec::new())
    } else {
        Ok(vec![source])
    }
}

// None 表示原始记录损坏，不是可直接覆盖的空数组；读取数据库本身失败仍返回错误。
pub(crate) fn stored_catalog_extras(db: &Database) -> rusqlite::Result<Option<Vec<String>>> {
    if let Some(json) = db.get_setting(CATALOG_SOURCES)? {
        return Ok(parse_sources(&json, true).ok());
    }
    let legacy = db.get_setting(LEGACY_CATALOG_SOURCE)?.unwrap_or_default();
    Ok(Some(legacy_catalog_sources(&legacy).unwrap_or_default()))
}

/// Resolve the same source preference from keys already fetched in a settings map.
pub(super) fn catalog_extras_from_settings(
    stored: &std::collections::HashMap<String, String>,
) -> Option<Vec<String>> {
    match stored.get(CATALOG_SOURCES) {
        Some(json) => parse_sources(json, true).ok(),
        None => Some(
            stored
                .get(LEGACY_CATALOG_SOURCE)
                .and_then(|value| legacy_catalog_sources(value).ok())
                .unwrap_or_default(),
        ),
    }
}

pub(crate) fn catalog_extras(db: &Database) -> rusqlite::Result<Vec<String>> {
    Ok(stored_catalog_extras(db)?.unwrap_or_default())
}

pub(crate) fn migrate_catalog_sources(db: &Database) -> AppResult<()> {
    db.with_immediate_transaction(|| {
        let Some(legacy) = db.get_setting(LEGACY_CATALOG_SOURCE)? else {
            return Ok(());
        };
        // 已写入的数组（包括 []）优先。旧值无效时原样留存以便修复，不将其传给 UI 或拉取层。
        if db.get_setting(CATALOG_SOURCES)?.is_none() {
            let Ok(sources) = legacy_catalog_sources(&legacy) else {
                return Ok(());
            };
            db.set_setting(CATALOG_SOURCES, &encode_sources(&sources)?)?;
        }
        db.remove_setting(LEGACY_CATALOG_SOURCE)
    })?;
    Ok(())
}

fn encode_sources(sources: &[String]) -> rusqlite::Result<String> {
    serde_json::to_string(sources)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))
}

/// 设置保存与备份恢复共用同一事务边界；调用者在提交之后刷新内存索引。
pub(crate) fn save_catalog_sources_in_tx(
    catalog: &crate::github::CatalogService,
    db: &Database,
    sources: &[String],
) -> rusqlite::Result<crate::github::catalog_service::CatalogProjection> {
    if let Some(raw) = db.get_setting(CATALOG_SOURCES)? {
        if parse_sources(&raw, true).is_err() {
            db.set_setting("catalog_source_urls_recovery", &raw)?;
        }
    }
    db.set_setting(CATALOG_SOURCES, &encode_sources(sources)?)?;
    db.remove_setting(LEGACY_CATALOG_SOURCE)?;
    crate::services::catalog_sync::reconcile_saved_sources(catalog, db, sources)?;
    catalog.read_projection(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{get_settings, save_setting_inner};
    use crate::{events::CoreEvent, github::CatalogService, AppState};

    #[test]
    fn migration_and_explicit_clear_survive_reopen_without_resurrection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.db");
        let custom = "https://example.org/custom.json";
        {
            let db = Database::open(&path).unwrap();
            db.set_setting(LEGACY_CATALOG_SOURCE, &format!(" {custom} "))
                .unwrap();
            assert_eq!(catalog_extras(&db).unwrap(), [custom]);
            migrate_catalog_sources(&db).unwrap();
            assert_eq!(db.get_setting(LEGACY_CATALOG_SOURCE).unwrap(), None);
        }
        {
            let db = Database::open(&path).unwrap();
            migrate_catalog_sources(&db).unwrap();
            assert_eq!(catalog_extras(&db).unwrap(), [custom]);
            let state = AppState::test_with(db, CatalogService::new_empty());
            save_setting_inner(&state, CATALOG_SOURCES, "[]").unwrap();
            state
                .db()
                .unwrap()
                .set_setting(LEGACY_CATALOG_SOURCE, custom)
                .unwrap();
        }
        for _ in 0..2 {
            let db = Database::open(&path).unwrap();
            migrate_catalog_sources(&db).unwrap();
            assert!(catalog_extras(&db).unwrap().is_empty());
            assert_eq!(db.get_setting(LEGACY_CATALOG_SOURCE).unwrap(), None);
            assert_eq!(
                db.get_setting(CATALOG_SOURCES).unwrap().as_deref(),
                Some("[]")
            );
        }
    }

    #[test]
    fn migration_rolls_back_new_key_when_removing_legacy_value_fails() {
        let db = Database::open_in_memory().unwrap();
        db.set_setting(LEGACY_CATALOG_SOURCE, "safe.json").unwrap();
        db.exec_write(
            "CREATE TRIGGER reject_migration BEFORE DELETE ON user_settings
             WHEN OLD.key = 'catalog_source_url' BEGIN SELECT RAISE(ABORT, 'blocked'); END",
            [],
        )
        .unwrap();
        assert!(migrate_catalog_sources(&db).is_err());
        assert!(db.get_setting(CATALOG_SOURCES).unwrap().is_none());
        assert_eq!(catalog_extras(&db).unwrap(), ["safe.json"]);
    }

    #[test]
    fn migration_hides_defaults_and_preserves_unsafe_legacy_value_without_using_it() {
        let official = crate::config::CatalogConfig::default().default_source_url;
        for value in [" ", "default", official.as_str(), "smb://host/catalog.json"] {
            let db = Database::open_in_memory().unwrap();
            db.set_setting(LEGACY_CATALOG_SOURCE, value).unwrap();
            migrate_catalog_sources(&db).unwrap();
            if value.starts_with("smb:") {
                assert_eq!(
                    db.get_setting(LEGACY_CATALOG_SOURCE).unwrap().as_deref(),
                    Some(value)
                );
            }
            let state = AppState::test_with(db, CatalogService::new_empty());
            let settings = get_settings(&state).unwrap();
            assert!(!settings.contains_key(LEGACY_CATALOG_SOURCE));
            assert_eq!(settings[CATALOG_SOURCES], "[]");
        }
    }

    #[test]
    fn save_preserves_order_canonicalizes_and_rejects_invalid_changes_atomically() {
        let state = AppState::test_with(
            Database::open_in_memory().unwrap(),
            CatalogService::new_empty(),
        );
        let mut events = state.events.subscribe();
        assert_eq!(get_settings(&state).unwrap()[CATALOG_SOURCES], "[]");
        let input = r#"[ " HTTPS://z.test/index.json ", " /tmp/a.json " ]"#;
        let saved = r#"["https://z.test/index.json","/tmp/a.json"]"#;
        save_setting_inner(&state, CATALOG_SOURCES, input).unwrap();
        assert!(matches!(events.try_recv(), Ok(CoreEvent::CatalogSynced)));
        assert!(save_setting_inner(&state, LEGACY_CATALOG_SOURCE, "x.json").is_err());

        let official = crate::config::CatalogConfig::default().default_source_url;
        let repeated: Vec<String> = (0..=MAX_SOURCES).map(|n| format!("{n}.json")).collect();
        for bad in [
            "",
            "null",
            "{}",
            "[42]",
            r#"[""]"#,
            r#"["    "]"#,
            r#"["https://z.test/index.json", " https://z.test/index.json "]"#,
            r#"["https://Z.TEST:443/a", "https://z.test/a#fragment"]"#,
            r#"["file:///tmp/a.json", "/tmp/a.json"]"#,
            r#"["https://user:pw@host/c.json"]"#,
            r#"["https:///host"]"#,
            r#"["https://host/%XX"]"#,
            r#"["https://not valid/a"]"#,
            r#"["file://host/share/catalog.json"]"#,
            r#"["file:///%2Fhost/share/catalog.json"]"#,
            r#"["\\\\?\\UNC\\host\\share\\c.json"]"#,
            &serde_json::to_string(&[format!("{official}#part")]).unwrap(),
            &serde_json::to_string(&repeated).unwrap(),
            &serde_json::to_string(&["x".repeat(MAX_URL_BYTES + 1)]).unwrap(),
            &format!("[]{}", " ".repeat(MAX_LIST_BYTES)),
        ] {
            assert!(
                save_setting_inner(&state, CATALOG_SOURCES, bad).is_err(),
                "{bad}"
            );
        }
        assert_eq!(get_settings(&state).unwrap()[CATALOG_SOURCES], saved);
        assert_eq!(
            state
                .db()
                .unwrap()
                .get_setting(CATALOG_SOURCES)
                .unwrap()
                .as_deref(),
            Some(saved)
        );
        assert!(events.try_recv().is_err());
    }
}
