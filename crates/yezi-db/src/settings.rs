use super::{clean, now_secs, Database};
use rusqlite::{params, Result};
use std::collections::HashMap;

/// 应用详情缓存保鲜期（TTL）默认值（分钟，读取同步后的策略快照）。
pub fn default_detail_cache_ttl_minutes() -> i64 {
    yezi_model::runtime_policy::get_db_runtime_policy().detail_ttl_minutes
}
/// 详情缓存 TTL 有效挡位（分钟）：0 表示每次实时校验。
pub const DETAIL_CACHE_TTL_VALID_MINUTES: [i64; 5] = [0, 10, 60, 360, 1440];

/// 通用图片磁盘缓存配额默认值（兆字节）。
pub fn default_asset_cache_max_mb() -> u64 {
    yezi_model::runtime_policy::get_db_runtime_policy().asset_max_mb
}

/// 通用图片磁盘缓存配额默认值（文件数）。
pub fn default_asset_cache_max_files() -> usize {
    yezi_model::runtime_policy::get_db_runtime_policy().asset_max_files
}

/// 将任意输入归一化到图片缓存配额有效值；非法值回退运行期策略的默认值。
pub fn normalize_asset_cache_max_mb(mb: u64) -> u64 {
    if mb > 0 {
        mb
    } else {
        default_asset_cache_max_mb()
    }
}

/// 将任意输入归一化到图片缓存配额有效值；非法值回退运行期策略的默认值。
pub fn normalize_asset_cache_max_files(files: usize) -> usize {
    if files > 0 {
        files
    } else {
        default_asset_cache_max_files()
    }
}

/// 运行错误策略默认值（读取同步后的策略快照）。
pub fn default_strict_errors() -> bool {
    yezi_model::runtime_policy::get_db_runtime_policy().strict_errors
}

/// 解析严格开关文本：`true`/`1` 为开，`false`/`0` 为关，其余返回 None。
pub fn parse_strict_errors(value: &str) -> Option<bool> {
    match clean(value).to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// 将任意输入归一化到严格开关有效值；非法值回退运行期策略的默认值。
pub fn normalize_strict_errors(value: &str) -> bool {
    parse_strict_errors(value).unwrap_or_else(default_strict_errors)
}

/// 关注通知频率默认值（每天至多通知一次）。
pub const WATCH_NOTIFY_FREQUENCY_DEFAULT: &str = "daily";
/// 关注通知频率有效值：`startup`（每次启动检查即通知）/`daily`。
pub const WATCH_NOTIFY_FREQUENCY_VALID: [&str; 2] = ["startup", "daily"];

/// 将任意输入归一化到关注通知频率有效值；非法值回退默认 `daily`。
pub fn normalize_watch_notify_frequency(value: &str) -> String {
    let clean_value = clean(value).to_lowercase();
    if WATCH_NOTIFY_FREQUENCY_VALID.contains(&clean_value.as_str()) {
        clean_value
    } else {
        WATCH_NOTIFY_FREQUENCY_DEFAULT.to_string()
    }
}

/// 将任意输入归一化到 TTL 有效挡位；非法值回退运行期策略的默认值。
pub fn normalize_detail_cache_ttl(minutes: i64) -> i64 {
    if DETAIL_CACHE_TTL_VALID_MINUTES.contains(&minutes) {
        minutes
    } else {
        default_detail_cache_ttl_minutes()
    }
}

/// 设置项写入侧统一清洗：仅对存在有效值集的键归一化，其余原样透传。
pub fn normalize_setting_value(key: &str, value: &str) -> String {
    if key == "detail_cache_ttl_minutes" {
        clean(value)
            .parse::<i64>()
            .map(normalize_detail_cache_ttl)
            .unwrap_or_else(|_| default_detail_cache_ttl_minutes())
            .to_string()
    } else if key == "asset_cache_max_mb" {
        clean(value)
            .parse::<u64>()
            .map(normalize_asset_cache_max_mb)
            .unwrap_or_else(|_| default_asset_cache_max_mb())
            .to_string()
    } else if key == "asset_cache_max_files" {
        clean(value)
            .parse::<usize>()
            .map(normalize_asset_cache_max_files)
            .unwrap_or_else(|_| default_asset_cache_max_files())
            .to_string()
    } else if key == "watch_notify_frequency" {
        normalize_watch_notify_frequency(value)
    } else if key == "strict_errors" {
        normalize_strict_errors(value).to_string()
    } else if key == "custom_scan_dirs" {
        yezi_model::scan_dirs::parse_and_validate_json(value)
            .and_then(|dirs| serde_json::to_string(&dirs).map_err(|e| e.to_string()))
            .unwrap_or_else(|_| value.to_string())
    } else {
        value.to_string()
    }
}

/// 配置回退泛型（DB 设置优先，解析/归一化失败回退基线）。
pub(crate) fn get_or_config<T>(
    stored: Option<String>,
    parse: impl FnOnce(&str) -> Option<T>,
    normalize: impl FnOnce(T) -> T,
    fallback: impl FnOnce() -> T,
) -> T {
    stored
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .and_then(parse)
        .map(normalize)
        .unwrap_or_else(fallback)
}

/// GPUI 界面偏好键名常量（`ui_prefs` 表，独立于 `user_settings` 与备份导入导出白名单）。
pub const UI_PREF_PLATFORM_FILTER: &str = "ui.filter.platforms";
pub const UI_PREF_TRENDS_OPTS: &str = "ui.trends.opts";
pub const UI_PREF_STARRED_OPTS: &str = "ui.starred.opts";
pub const UI_PREF_RECENT_VIEWS_MASK: &str = "ui.recent.views_mask";
pub const UI_PREF_PENDING_SECTIONS: &str = "ui.pending.section_prefs";
/// 侧栏展开时的宽度，JSON 数字，单位是标准像素（见 `docs/guides/layout.md`）。
pub const UI_PREF_SIDEBAR_WIDTH: &str = "ui.sidebar.width";

/// 校验 `ui_prefs` 键名：必须采用 `ui.<domain>.<name>` 形态，仅允许 ASCII 字母数字与 `.`/`_`/`-`。
pub fn validate_ui_pref_key(key: &str) -> std::result::Result<&str, String> {
    let trimmed = key.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("UI 偏好键名不能为空且长度不得超过 128".to_string());
    }
    let Some(rest) = trimmed.strip_prefix("ui.") else {
        return Err(format!("UI 偏好键名必须以 `ui.` 开头: {}", trimmed));
    };
    if rest.is_empty()
        || !rest.contains('.')
        || rest.starts_with('.')
        || rest.ends_with('.')
        || rest.contains("..")
    {
        return Err(format!(
            "UI 偏好键名必须符合 `ui.<domain>.<name>`: {}",
            trimmed
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(format!("UI 偏好键名包含非法字符: {}", trimmed));
    }
    Ok(trimmed)
}

impl Database {
    pub fn get_ui_pref(&self, key: &str) -> Result<Option<String>> {
        self.query_scalar_opt(
            "SELECT value FROM ui_prefs WHERE key = ?1",
            params![clean(key)],
        )
    }

    pub fn set_ui_pref(&self, key: &str, value: &str) -> Result<()> {
        let now = now_secs();
        self.exec_write(
            r#"
            INSERT INTO ui_prefs (key, value, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at;
            "#,
            params![clean(key), value, now],
        )?;
        Ok(())
    }

    /// Insert a migrated preference only if no other shell has populated it.
    pub fn insert_ui_pref_if_missing(&self, key: &str, value: &str) -> Result<()> {
        self.exec_write(
            "INSERT INTO ui_prefs (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO NOTHING",
            params![clean(key), value, now_secs()],
        )?;
        Ok(())
    }

    pub fn remove_ui_pref(&self, key: &str) -> Result<()> {
        self.exec_write("DELETE FROM ui_prefs WHERE key = ?1", params![clean(key)])?;
        Ok(())
    }

    pub fn get_all_ui_prefs(&self) -> Result<HashMap<String, String>> {
        let pairs: Vec<(String, String)> =
            self.query_vec("SELECT key, value FROM ui_prefs", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        Ok(pairs.into_iter().collect())
    }

    /// Fetch just the preference keys needed for one shell startup.
    pub fn get_ui_prefs(&self, keys: &[&str]) -> Result<HashMap<String, String>> {
        let mut result = HashMap::new();
        for chunk in keys.chunks(crate::BATCH_CHUNK) {
            let marks = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!("SELECT key, value FROM ui_prefs WHERE key IN ({marks})");
            let rows = self.query_vec_uncached(&sql, rusqlite::params_from_iter(chunk), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            result.extend(rows);
        }
        Ok(result)
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.query_scalar_opt(
            "SELECT value FROM user_settings WHERE key = ?1",
            params![key],
        )
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.exec_write(
            r#"
            INSERT INTO user_settings (key, value)
            VALUES (?1, ?2)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value;
            "#,
            params![key, value],
        )?;
        Ok(())
    }

    pub fn migrate_legacy_mirror(&self, previous: &str, prefix: &str) -> Result<bool> {
        Ok(self.exec_write(
            "UPDATE user_settings SET value = ?1 WHERE key = 'active_mirror' AND value = ?2",
            params![prefix, previous],
        )? == 1)
    }

    pub fn remove_setting(&self, key: &str) -> Result<()> {
        self.exec_write("DELETE FROM user_settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn get_all_settings(&self) -> Result<HashMap<String, String>> {
        let pairs: Vec<(String, String)> =
            self.query_vec("SELECT key, value FROM user_settings", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        Ok(pairs.into_iter().collect())
    }

    /// 读取应用详情缓存保鲜期 TTL（分钟，缺省回退运行期策略的默认值）。
    pub fn get_detail_cache_ttl_minutes(&self) -> i64 {
        get_or_config(
            self.get_setting("detail_cache_ttl_minutes").ok().flatten(),
            |s| clean(s).parse::<i64>().ok(),
            normalize_detail_cache_ttl,
            default_detail_cache_ttl_minutes,
        )
    }

    /// 读取通用图片磁盘缓存配额上限（兆字节）。
    pub fn get_asset_cache_max_mb(&self) -> u64 {
        get_or_config(
            self.get_setting("asset_cache_max_mb").ok().flatten(),
            |s| clean(s).parse::<u64>().ok(),
            normalize_asset_cache_max_mb,
            default_asset_cache_max_mb,
        )
    }

    /// 读取通用图片磁盘缓存配额上限（文件数）。
    pub fn get_asset_cache_max_files(&self) -> usize {
        get_or_config(
            self.get_setting("asset_cache_max_files").ok().flatten(),
            |s| clean(s).parse::<usize>().ok(),
            normalize_asset_cache_max_files,
            default_asset_cache_max_files,
        )
    }

    /// 读取运行错误策略（用户设置 > 运行期配置 > 构建类型默认值）。
    pub fn is_strict_errors(&self) -> bool {
        self.get_setting("strict_errors")
            .ok()
            .flatten()
            .map(|v| normalize_strict_errors(&v))
            .unwrap_or_else(default_strict_errors)
    }

    pub fn get_host_token(&self, host: &str) -> Result<Option<String>> {
        let val: Option<String> = self.query_scalar_opt(
            "SELECT token FROM host_tokens WHERE host = ?1",
            params![clean(host).to_lowercase()],
        )?;
        Ok(val.filter(|t| !clean(t).is_empty()))
    }

    /// Bump the durable quota ownership slot in the same transaction that replaces the OAuth token.
    /// This identifier is private bookkeeping, not a token, its digest, or an exported setting.
    pub fn advance_oauth_quota_owner(&self) -> Result<()> {
        self.require_transaction()?;
        const EPOCH: &str = "_internal_github_quota_epoch";
        let mut current = self
            .get_setting(EPOCH)?
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        // If an older profile is partially restored, don't reuse any durable
        // owner number that is still present on a quota row.
        for host in ["github.com", "api.github.com"] {
            let prior = self
                .get_setting(Self::github_quota_marker(host).unwrap())?
                .and_then(|value| value.strip_prefix("oauth:")?.parse::<u64>().ok())
                .unwrap_or(0);
            current = current.max(prior);
        }
        let next = current
            .checked_add(1)
            .ok_or(rusqlite::Error::InvalidQuery)?;
        self.set_setting(EPOCH, &next.to_string())
    }

    fn current_github_quota_owner(&self) -> Result<Option<String>> {
        if self
            .get_setting("github_oauth_token")?
            .is_some_and(|token| !token.trim().is_empty())
        {
            // Legacy persisted counters had no credential provenance.
            Ok(self
                .get_setting("_internal_github_quota_epoch")?
                .map(|epoch| format!("oauth:{epoch}")))
        } else {
            Ok(Some("no-oauth".into()))
        }
    }

    fn github_quota_marker(host: &str) -> Option<&'static str> {
        match host {
            "github.com" => Some("_internal_quota_owner_github"),
            "api.github.com" => Some("_internal_quota_owner_github_api"),
            _ => None,
        }
    }

    pub fn update_host_rate_limit(
        &self,
        host: &str,
        remaining: Option<u32>,
        limit: Option<u32>,
        reset: Option<i64>,
    ) -> Result<()> {
        self.update_host_rate_limit_batch(&[yezi_model::models::HostQuotaEvent {
            resource: Default::default(),
            host: host.to_ascii_lowercase(),
            rate_limit_remaining: remaining,
            rate_limit_limit: limit,
            rate_limit_reset: reset,
            revision: 0,
        }])
    }

    /// Atomically commit the latest counters and the scope under which they were observed.
    /// The enclosing runtime credential lock excludes an account transition between admission and commit.
    pub fn update_host_rate_limit_batch(
        &self,
        events: &[yezi_model::models::HostQuotaEvent],
    ) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let now = now_secs();
        self.with_immediate_transaction(|| {
            let owner = if events.iter().any(|event| Self::github_quota_marker(&clean(&event.host).to_ascii_lowercase()).is_some()) {
                match self.current_github_quota_owner()? {
                    Some(owner) => Some(owner),
                    None => {
                        // Existing users can keep their saved token on upgrade.
                        // Seed an owner only with the first *fresh* successful
                        // batch; unscoped old data never becomes trusted.
                        self.advance_oauth_quota_owner()?;
                        self.current_github_quota_owner()?
                    }
                }
            } else {
                None
            };
            // host_tokens 只保存主机默认配额。搜索和 GraphQL 配额随会话失效。
            for event in events.iter().filter(|e| e.resource == yezi_model::models::QuotaResource::Core) {
                let host = clean(&event.host).to_ascii_lowercase();
                self.exec_write(
                    r#"
                    INSERT INTO host_tokens (host, token, rate_limit_remaining, rate_limit_limit, rate_limit_reset, updated_at)
                    VALUES (?1, '', ?2, ?3, ?4, ?5)
                    ON CONFLICT(host) DO UPDATE SET
                        rate_limit_remaining = excluded.rate_limit_remaining,
                        rate_limit_limit = excluded.rate_limit_limit,
                        rate_limit_reset = excluded.rate_limit_reset,
                        updated_at = excluded.updated_at;
                    "#,
                    params![host, event.rate_limit_remaining, event.rate_limit_limit, event.rate_limit_reset, now],
                )?;
                if let Some(key) = Self::github_quota_marker(&host) {
                    if let Some(owner) = &owner {
                        self.set_setting(key, owner)?;
                    } else {
                        self.remove_setting(key)?;
                    }
                }
            }
            Ok(())
        })
    }

    /// Persisted quotas for the active durable account scope (by canonical host).
    pub fn list_host_quotas(&self) -> Result<Vec<yezi_model::models::HostQuotaEvent>> {
        self.in_read_scope(|| {
            let rows = self.query_vec(
                r#"
            SELECT host, rate_limit_remaining, rate_limit_limit, rate_limit_reset
            FROM host_tokens
            WHERE rate_limit_remaining IS NOT NULL
               OR rate_limit_limit IS NOT NULL
               OR rate_limit_reset IS NOT NULL
            ORDER BY host ASC
            "#,
                [],
                |row| {
                    Ok(yezi_model::models::HostQuotaEvent {
                        resource: Default::default(),
                        host: row.get(0)?,
                        rate_limit_remaining: row.get(1)?,
                        rate_limit_limit: row.get(2)?,
                        rate_limit_reset: row.get(3)?,
                        revision: 0,
                    })
                },
            )?;
            let mut result = Vec::with_capacity(rows.len());
            let owner = self.current_github_quota_owner()?;
            for row in rows {
                if let Some(key) = Self::github_quota_marker(&row.host) {
                    if owner.is_none() || self.get_setting(key)? != owner {
                        continue;
                    }
                }
                result.push(row);
            }
            Ok(result)
        })
    }
}
