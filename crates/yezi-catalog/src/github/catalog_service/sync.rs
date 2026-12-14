use crate::github::models::CatalogItem;
use crate::github::CatalogService;

/// 当 `url` 为官方默认软件源时返回 true（空字符串同样由调用方视为默认源，并在发起同步前进行解析）。
pub fn is_default_catalog_source(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return true;
    }
    let default_url = crate::config::get_project_config()
        .catalog
        .default_source_url
        .trim()
        .to_string();
    trimmed == default_url
}

/// 清单实际来源通道（同步宽事件 `via` 字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogVia {
    /// 首跳：清单池（跟随系统代理）。
    Direct,
    /// 官方默认源经加速镜像回退。
    Mirror,
    /// 本地 `file://` / 路径。
    Local,
}

impl std::fmt::Display for CatalogVia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CatalogVia::Direct => "direct",
            CatalogVia::Mirror => "mirror",
            CatalogVia::Local => "local",
        })
    }
}

/// 远程清单拉取结果：`items == None` 即 304 未变更。
#[derive(Debug)]
pub struct RemoteCatalogFetch {
    pub items: Option<Vec<CatalogItem>>,
    pub etag: Option<String>,
    pub via: CatalogVia,
}

/// 本地清单文件读取：以 mtime 合成弱 ETag，命中缓存 ETag 即视为未变更。
fn fetch_local_catalog(url: &str, cached_etag: Option<&str>) -> Result<RemoteCatalogFetch, String> {
    let clean_path = if let Some(stripped) = url.strip_prefix("file://") {
        let trimmed = stripped.trim_start_matches('/');
        if trimmed.len() >= 2 && trimmed.chars().nth(1) == Some(':') {
            trimmed.to_string()
        } else {
            stripped.to_string()
        }
    } else {
        url.to_string()
    };

    let path = std::path::Path::new(&clean_path);
    if !path.exists() {
        return Err(format!("本地收录清单文件不存在: {}", clean_path));
    }

    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("读取本地收录清单文件元数据失败 ({}): {}", clean_path, e))?;
    let mtime = metadata
        .modified()
        .map(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        })
        .unwrap_or(0);
    let local_etag = format!("W/\"local-{}\"", mtime);

    if cached_etag == Some(local_etag.as_str()) {
        return Ok(RemoteCatalogFetch {
            items: None,
            etag: None,
            via: CatalogVia::Local,
        });
    }

    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("读取本地清单内容失败 ({}): {}", clean_path, e))?;
    let items: Vec<CatalogItem> =
        serde_json::from_str(&text).map_err(|e| format!("解析本地收录清单 JSON 失败: {}", e))?;
    Ok(RemoteCatalogFetch {
        items: Some(items),
        etag: Some(local_etag),
        via: CatalogVia::Local,
    })
}

/// 远端清单响应体上限：16 MiB（现行清单约 0.4 MiB），超限视为不可重试失败。
const MAX_CATALOG_BYTES: usize = 16 * 1024 * 1024;

/// 镜像清单严格校验：拒绝空数组与任一非法 `Canonical App Id`，防止门户页/截断响应覆盖目录。
fn validate_mirrored_catalog(items: &[CatalogItem]) -> Result<(), String> {
    if items.is_empty() {
        return Err("镜像返回空清单".to_string());
    }
    if let Some(bad) = items
        .iter()
        .find(|i| crate::forge::canonical_app_id(&i.id).is_none())
    {
        return Err(format!(
            "镜像清单含非法应用标识: {}",
            crate::log_support::short_reason(&bad.id)
        ));
    }
    Ok(())
}

impl CatalogService {
    /// 清单拉取（不开启镜像回退）：返回 `(items, etag)`，`items == None` 即未变更。
    pub async fn fetch_remote_catalog(
        &self,
        url: &str,
        cached_etag: Option<&str>,
    ) -> Result<(Option<Vec<CatalogItem>>, Option<String>), String> {
        self.fetch_remote_catalog_with_fallback(url, cached_etag, None)
            .await
            .map(|f| (f.items, f.etag))
    }

    /// 清单拉取唯一分发：本地文件（`file://` 或无 http(s) scheme）读盘；远程经 HTTP，
    /// 仅官方默认源（[`is_default_catalog_source`]）在首跳传输失败 / 429 / 5xx 时经
    /// `mirror_prefix` 重试一次，自定义源与本地文件恒不改写。
    pub async fn fetch_remote_catalog_with_fallback(
        &self,
        url: &str,
        cached_etag: Option<&str>,
        mirror_prefix: Option<&str>,
    ) -> Result<RemoteCatalogFetch, String> {
        let is_remote = url.starts_with("http://") || url.starts_with("https://");
        if !is_remote {
            let (url, etag) = (url.to_string(), cached_etag.map(str::to_string));
            return tokio::task::spawn_blocking(move || fetch_local_catalog(&url, etag.as_deref()))
                .await
                .map_err(|e| e.to_string())?;
        }
        let mirror = mirror_prefix.filter(|_| is_default_catalog_source(url));
        self.fetch_http_catalog(url, cached_etag, mirror).await
    }

    /// HTTP 清单拉取：经共享无令牌清单传输（[`crate::forge::http::fetch_manifest_with_mirror_fallback`]）；
    /// 非 304 响应只做单次 JSON 解析，镜像通道额外执行严格结构校验，镜像侧 ETag 不落库。
    pub(crate) async fn fetch_http_catalog(
        &self,
        url: &str,
        cached_etag: Option<&str>,
        mirror_prefix: Option<&str>,
    ) -> Result<RemoteCatalogFetch, String> {
        let fetched = crate::forge::http::fetch_manifest_with_mirror_fallback(
            &crate::forge::http::manifest_client(),
            crate::forge::http::ManifestRequest {
                url,
                cached_etag,
                mirror_prefix,
                max_bytes: MAX_CATALOG_BYTES,
                label: "收录清单",
            },
            |body, source| {
                let items: Vec<CatalogItem> = serde_json::from_slice(&body)
                    .map_err(|e| format!("解析收录清单 JSON 失败: {e}"))?;
                if source == crate::forge::http::ManifestSource::Mirror {
                    validate_mirrored_catalog(&items)?;
                }
                Ok(items)
            },
        )
        .await?;
        let via = if fetched.via_mirror {
            CatalogVia::Mirror
        } else {
            CatalogVia::Direct
        };
        Ok(RemoteCatalogFetch {
            items: fetched.payload,
            etag: fetched.etag,
            via,
        })
    }
}

/// 收录申请前置门禁：仅未提交的 collected 系行可进入 Issue 预填 / 标记已提交。
pub fn ensure_collected_for_pr(entry: &crate::db::CustomAppEntry) -> Result<(), String> {
    if entry.status == crate::db::custom_apps::CUSTOM_APP_STATUS_SUBMITTED {
        return Err(format!("已提交行不可重复提交: {}", entry.id));
    }
    if !crate::db::custom_apps::is_collected_status(&entry.status) {
        return Err("须先收录进本地再提交 Issue".to_string());
    }
    Ok(())
}

/// 首次启动播种：仅当 `catalog_apps` 为空时从配置种子 `catalog.json` 写入。
/// 种子反序列化失败记 warn 并按空种子继续（目录随后由远端清单同步补齐）。
fn seed_catalog_from_config_if_empty(db: &crate::db::Database) -> rusqlite::Result<bool> {
    if db.count_catalog_apps()? > 0 {
        return Ok(false);
    }
    let json = crate::config::get_project_config()
        .catalog
        .load_catalog_json();
    let seed_items: Vec<CatalogItem> = match serde_json::from_str(&json) {
        Ok(items) => items,
        Err(e) => {
            let mut ev = crate::z_log::WideEvent::new("catalog", "seed parse failed");
            ev.field("reason", &e);
            ev.warn();
            Vec::new()
        }
    };
    db.seed_catalog_apps_if_empty(&seed_items)
}

/// 按数据库目录口径（`catalog_apps` + 本地库）校准收藏与关注的 `is_cataloged` 标记；
/// 只读 `id` 列，仅写入标记变化的行（可在调用方事务内执行）。
fn backfill_cataloged_flags(db: &crate::db::Database) -> rusqlite::Result<()> {
    let cataloged_ids = db.list_cataloged_ids()?;
    let is_hit = |raw: &str| -> bool {
        crate::forge::canonical_app_id(raw)
            .map(|c| cataloged_ids.contains(&c))
            .unwrap_or(false)
    };
    for f in &db.get_favorite_entries()? {
        let hit = is_hit(&f.app_id);
        if hit != f.is_cataloged {
            db.set_favorite_cataloged(&f.app_id, hit)?;
        }
    }
    for w in &db.get_watched_apps()? {
        let hit = is_hit(&w.app_id);
        if hit != w.is_cataloged {
            db.set_watched_cataloged(&w.app_id, hit)?;
        }
    }
    Ok(())
}

fn log_backfill_failure(reason: &rusqlite::Error) {
    let mut ev = crate::z_log::WideEvent::new("app", "backfill cataloged flags failed");
    ev.field(
        "reason",
        crate::log_support::short_reason(&reason.to_string()),
    );
    ev.warn();
}

/// 本地库条目进入收录态：图标轮换槽以 L1 目录图标为准并同步详情图标。
fn mark_icon_cycle_cataloged(db: &crate::db::Database, item: &CatalogItem) {
    let icon = item.icon.trim();
    if icon.is_empty() {
        return;
    }
    let clean_id = crate::forge::canonical_lookup_id(&item.id);
    let mut cycle = db
        .get_icon_cycle(&clean_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| crate::db::AppIconCycle::new(&clean_id, &item.owner, &item.repo));
    cycle.is_cataloged = true;
    if cycle.l1_url != icon {
        cycle.cache_file = String::new();
    }
    cycle.l1_url = icon.to_string();
    cycle.selected_url = icon.to_string();
    cycle.level = 1;
    cycle.pinned = false;
    let _ = db.upsert_icon_cycle(&cycle);
    let _ = db.sync_detail_icon(&clean_id, icon);
}

/// 本地库条目离开收录态：清空 L1 槽与磁盘缓存指针，图标回归 L2+ 轮换。
fn mark_icon_cycle_uncataloged(db: &crate::db::Database, clean_id: &str) {
    if let Ok(Some(mut cycle)) = db.get_icon_cycle(clean_id) {
        cycle.is_cataloged = false;
        cycle.l1_url = String::new();
        cycle.cache_file = String::new();
        let _ = db.upsert_icon_cycle(&cycle);
    }
}

/// 目录持久化权威：`catalog_apps` / `custom_apps` 写入与内存索引、收藏/关注收录标记、
/// `app_icon_cycles` L1 槽及 `repo_card_cache` 已收录行清理在同一入口内保持一致。
/// 所有方法接收调用方已持锁的 `&Database`。
impl CatalogService {
    /// 启动装载：空库播种 → 内存装载远端精选与本地库 → 收录标记校准 → 清理已收录富卡行。
    pub fn initialize_from_db(&self, db: &crate::db::Database) {
        let _ = seed_catalog_from_config_if_empty(db);
        self.sync_from_db(db);
        if let Err(e) = backfill_cataloged_flags(db) {
            log_backfill_failure(&e);
        }
        let _ = db.purge_cataloged_repo_cards();
    }

    /// 远端清单权威覆盖：单事务内替换 `catalog_apps`、退役已转正草稿、校准收录标记、
    /// 清理已收录富卡行并可选落盘 ETag（防目录写失败导致假 304）；提交后刷新内存目录。
    /// 返回本次转正归档的草稿 id。
    pub fn apply_remote_manifest(
        &self,
        db: &crate::db::Database,
        items: &[CatalogItem],
        etag_entry: Option<(&str, &str, i64)>,
    ) -> rusqlite::Result<Vec<String>> {
        let graduated = db.with_immediate_transaction(|| {
            db.replace_catalog_apps_in_tx(items)?;
            let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
            let graduated = db.retire_custom_apps_in_tx(&ids)?;
            backfill_cataloged_flags(db)?;
            db.purge_cataloged_repo_cards()?;
            if let Some((url, etag, now)) = etag_entry {
                db.save_etag(url, etag, "[]", now)?;
            }
            Ok(graduated)
        })?;
        self.sync_from_db(db);
        Ok(graduated)
    }

    /// 暂存本地草稿（宽松校验，强制 `is_verified = false`）。新建行为 `draft`；
    /// 已存在行保留原状态与 `pr_url`，处于本地库态时同步图标槽并清理富卡行。
    pub fn save_custom_draft(
        &self,
        db: &crate::db::Database,
        item: CatalogItem,
    ) -> crate::AppResult<crate::db::CustomAppEntry> {
        self.persist_custom_draft(db, item, None)
    }

    pub fn write_custom_draft(
        &self,
        db: &crate::db::Database,
        item: CatalogItem,
        intent: crate::db::custom_apps::DraftWrite,
    ) -> crate::AppResult<crate::db::CustomAppEntry> {
        self.persist_custom_draft(db, item, Some(intent))
    }

    fn persist_custom_draft(
        &self,
        db: &crate::db::Database,
        item: CatalogItem,
        intent: Option<crate::db::custom_apps::DraftWrite>,
    ) -> crate::AppResult<crate::db::CustomAppEntry> {
        use crate::db::custom_apps::{resolve_license_gate, validate_custom_item, ValidateMode};
        let canonical =
            validate_custom_item(&item, ValidateMode::DraftLenient, &resolve_license_gate())
                .map_err(crate::AppError::invalid_input)?;
        let mut normalized = item;
        normalized.id = canonical;
        normalized.is_verified = false;
        let entry = match intent {
            Some(intent) => db.write_editor_payload(normalized, intent)?,
            None => db.upsert_custom_app_payload(&normalized)?,
        };
        if crate::db::custom_apps::is_local_library_status(&entry.status) {
            mark_icon_cycle_cataloged(db, &entry.item);
            let _ = db.purge_cataloged_repo_cards();
        }
        self.after_local_library_change(db);
        Ok(entry)
    }

    /// 草稿 → 本地已收录（严格校验，`is_verified` 保持 `false`）。
    pub fn collect_local_app(
        &self,
        db: &crate::db::Database,
        id: &str,
    ) -> crate::AppResult<crate::db::CustomAppEntry> {
        let key = crate::forge::canonical_lookup_id(id);
        let entry = db.mark_custom_app_collected(&key)?;
        mark_icon_cycle_cataloged(db, &entry.item);
        let _ = db.purge_cataloged_repo_cards();
        self.after_local_library_change(db);
        Ok(entry)
    }

    /// 本地已收录 → 草稿（仅未归档的已收录行）。
    pub fn revert_collected_to_draft(
        &self,
        db: &crate::db::Database,
        id: &str,
    ) -> crate::AppResult<crate::db::CustomAppEntry> {
        let key = crate::forge::canonical_lookup_id(id);
        let entry = db.revert_collected_to_draft(&key)?;
        mark_icon_cycle_uncataloged(db, &key);
        self.after_local_library_change(db);
        Ok(entry)
    }

    /// 撤回已提交标记：`submitted` → `collected` 并清空 `pr_url`（仍在本地库内）。
    pub fn withdraw_submitted(
        &self,
        db: &crate::db::Database,
        id: &str,
    ) -> crate::AppResult<crate::db::CustomAppEntry> {
        let key = crate::forge::canonical_lookup_id(id);
        let entry = db.withdraw_submitted(&key)?;
        self.after_local_library_change(db);
        Ok(entry)
    }

    /// 标记为已提交并记录 `pr_url`（仅允许未归档的 `collected` 行）。
    pub fn mark_submitted(
        &self,
        db: &crate::db::Database,
        id: &str,
        pr_url: &str,
    ) -> crate::AppResult<crate::db::CustomAppEntry> {
        let key = crate::forge::canonical_lookup_id(id);
        let entry = db
            .get_custom_app(&key)?
            .ok_or_else(|| crate::AppError::new(format!("草稿不存在: {}", key)))?;
        ensure_collected_for_pr(&entry).map_err(crate::AppError::new)?;
        let entry = db.mark_custom_app_submitted(&key, pr_url)?;
        self.after_local_library_change(db);
        Ok(entry)
    }

    /// 删除草稿或本地库条目（返回是否命中）。
    pub fn delete_custom_app(&self, db: &crate::db::Database, id: &str) -> crate::AppResult<bool> {
        let key = crate::forge::canonical_lookup_id(id);
        let hit = db.delete_custom_app(&key)?;
        if hit {
            mark_icon_cycle_uncataloged(db, &key);
        }
        self.after_local_library_change(db);
        Ok(hit)
    }

    /// 本地库变更收尾：重载内存 overlay 并按数据库口径校准收录标记。
    fn after_local_library_change(&self, db: &crate::db::Database) {
        self.sync_collected_from_db(db);
        if let Err(e) = backfill_cataloged_flags(db) {
            log_backfill_failure(&e);
        }
    }
}
