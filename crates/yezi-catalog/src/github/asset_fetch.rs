//! 通用图片磁盘缓存下载网关，命中或落盘后返回本地磁盘绝对路径。

use crate::icons::is_valid_image;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// 磁盘缓存有效期（秒）：30 天，命中且未过期直接复用。
const ASSET_TTL_SECS: u64 = 30 * 24 * 60 * 60;
/// 动态徽章短时代理缓存有效期（秒）：5 分钟，仅临时落盘，不入库、不进 30 天持久池。
pub const DYNAMIC_ASSET_TTL_SECS: i64 = 5 * 60;
/// 动态徽章短时代理条目上限。
const DYNAMIC_ASSET_MAX_ENTRIES: usize = 256;
/// 动态徽章短时代理总字节上限（8 MiB）。
const DYNAMIC_ASSET_MAX_BYTES: usize = 8 * 1024 * 1024;
/// 动态徽章临时代理子目录名（`<data_dir>/cache/assets-dynamic/`）。
const DYNAMIC_ASSETS_SUBDIR: &str = "assets-dynamic";
/// 单文件上限：5MB，超限丢弃并回退原地址。
const MAX_ASSET_BYTES: usize = 5 * 1024 * 1024;

#[derive(Clone)]
struct DynamicCacheEntry {
    path: PathBuf,
    size_bytes: usize,
    expires_at: i64,
    inserted_seq: u64,
}

#[derive(Default)]
struct DynamicAssetCache {
    entries: std::collections::HashMap<String, DynamicCacheEntry>,
    total_bytes: usize,
    seq: u64,
}

impl DynamicAssetCache {
    fn remove_entry(&mut self, key: &str) -> Option<PathBuf> {
        self.entries.remove(key).map(|removed| {
            self.total_bytes = self.total_bytes.saturating_sub(removed.size_bytes);
            removed.path
        })
    }

    fn get(&mut self, key: &str, now: i64) -> (Option<PathBuf>, Option<PathBuf>) {
        if let Some(entry) = self.entries.get(key) {
            if entry.expires_at > now {
                return (Some(entry.path.clone()), None);
            }
        }
        let expired_path = self.remove_entry(key);
        (None, expired_path)
    }

    fn insert(&mut self, key: String, path: PathBuf, size_bytes: usize, now: i64) -> Vec<PathBuf> {
        let mut stale_paths = Vec::new();
        if size_bytes > DYNAMIC_ASSET_MAX_BYTES {
            return stale_paths;
        }
        let expired_keys: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, v)| v.expires_at <= now)
            .map(|(k, _)| k.clone())
            .collect();
        for k in expired_keys {
            if let Some(removed_path) = self.remove_entry(&k) {
                if removed_path != path {
                    stale_paths.push(removed_path);
                }
            }
        }
        if let Some(prev_path) = self.remove_entry(&key) {
            if prev_path != path {
                stale_paths.push(prev_path);
            }
        }
        while self.entries.len() >= DYNAMIC_ASSET_MAX_ENTRIES
            || self.total_bytes + size_bytes > DYNAMIC_ASSET_MAX_BYTES
        {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, v)| v.inserted_seq)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(evicted_path) = self.remove_entry(&oldest_key) {
                if evicted_path != path {
                    stale_paths.push(evicted_path);
                }
            }
        }
        self.seq = self.seq.saturating_add(1);
        self.total_bytes += size_bytes;
        self.entries.insert(
            key,
            DynamicCacheEntry {
                path,
                size_bytes,
                expires_at: now + DYNAMIC_ASSET_TTL_SECS,
                inserted_seq: self.seq,
            },
        );
        stale_paths
    }
}

type PendingDeletes = std::collections::HashMap<PathBuf, Vec<crate::db::cache::AssetFile>>;
pub(crate) struct AssetCacheState {
    dynamic: Mutex<DynamicAssetCache>,
    dynamic_publication: Mutex<()>,
    publication: Mutex<()>,
    retry: Mutex<PendingDeletes>,
    quota: crate::icons::QuotaThrottle,
}

impl Default for AssetCacheState {
    fn default() -> Self {
        Self {
            dynamic: Default::default(),
            dynamic_publication: Mutex::new(()),
            publication: Mutex::new(()),
            retry: Mutex::default(),
            quota: crate::icons::QuotaThrottle::new(32, 64 * 1024 * 1024, None),
        }
    }
}

/// Remove only orphaned files from before startup. By the time deferred
/// maintenance runs, the shell may already be using newly published badges.
pub fn prune_startup_dynamic_assets(
    ctx: &crate::CatalogContext,
    cache_dir: &Path,
    startup: std::time::SystemTime,
) {
    let dir = cache_dir.join(DYNAMIC_ASSETS_SUBDIR);
    let _publication = ctx
        .assets
        .dynamic_publication
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
        return;
    }
    let active = match ctx.assets.dynamic.lock() {
        Ok(cache) => cache
            .entries
            .values()
            .filter(|entry| entry.path.starts_with(&dir))
            .map(|entry| entry.path.clone())
            .collect::<std::collections::HashSet<_>>(),
        Err(_) => return,
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !active.contains(&path)
            && std::fs::symlink_metadata(&path).is_ok_and(|meta| {
                meta.is_file() && meta.modified().is_ok_and(|mtime| mtime < startup)
            })
        {
            let _ = std::fs::remove_file(path);
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// 动态徽章域名/路径识别：命中后走 5 分钟临时代理，不写 SQLite 也不进 30 天持久缓存。
pub fn is_dynamic_asset_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("shields.io")
        || lower.contains("shields")
        || lower.contains("camo")
        || lower.contains("badge")
        || lower.contains("workflow")
}

/// 清理动态徽章临时缓存目录（`<cache_dir>/assets-dynamic/`）及对应的内存条目。
#[cfg(test)]
fn purge_dynamic_asset_dir_in_cache_dir(ctx: &crate::CatalogContext, cache_dir: &Path) {
    let dynamic_dir = cache_dir.join(DYNAMIC_ASSETS_SUBDIR);
    if let Ok(mut guard) = ctx.assets.dynamic.lock() {
        let keys: Vec<String> = guard
            .entries
            .iter()
            .filter(|(_, v)| v.path.starts_with(&dynamic_dir))
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            guard.remove_entry(&k);
        }
    }
    let _ = std::fs::remove_dir_all(&dynamic_dir);
}

/// 清理动态徽章临时缓存目录（`<data_dir>/cache/assets-dynamic/`）及对应的内存条目。
#[cfg(test)]
fn purge_dynamic_asset_dir(ctx: &crate::CatalogContext, data_dir: &Path) {
    purge_dynamic_asset_dir_in_cache_dir(ctx, &data_dir.join("cache"));
}

/// 规范地址薄委托：同一资源的缓存键来源。
/// 唯一实现为 `db::cache::canonical_asset_url`（嵌套包装归一，直链恒等）。
pub fn normalize_asset_url(url: &str) -> String {
    crate::db::cache::canonical_asset_url(url)
}

/// 地址 path 末段扩展名薄委托（唯一实现见共享嗅探模块）。
fn url_path_ext(url: &str) -> Option<String> {
    crate::icons::url_path_ext(url)
}

/// 扩展名白名单薄委托：无后缀放行到下载时验证，有后缀仅白名单通过。
fn url_ext_allowed(url: &str) -> bool {
    crate::icons::url_ext_allowed(url)
}

/// 响应 content-type 是否为图片。
fn is_image_content_type(value: &str) -> bool {
    let base = value.split(';').next().unwrap_or(value);
    base.trim().to_ascii_lowercase().starts_with("image/")
}

/// 是否为可缓存候选：http(s) + 非动态，有后缀时校验扩展名白名单。
pub fn should_cache_asset(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.starts_with("data:") || trimmed.starts_with("asset://") {
        return false;
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return false;
    }
    if is_dynamic_asset_url(trimmed) {
        return false;
    }
    url_ext_allowed(trimmed)
}

/// 字节魔数嗅探薄委托（唯一实现见共享模块，含 bmp）。
fn sniff_asset_mime(bytes: &[u8]) -> Option<&'static str> {
    crate::icons::sniff_image_mime(bytes)
}

/// 落盘扩展名薄委托：魔数优先，缺失时从 content-type 推断。
fn resolve_asset_ext(fresh: &DownloadedAsset) -> &'static str {
    crate::icons::resolve_ext(&fresh.bytes, &fresh.content_type)
}

/// 缓存键：规范地址的 sha256 前 16 位。
fn cache_stem(normalized: &str) -> String {
    let full = crate::sha256_digest_hex(normalized.as_bytes());
    full[..16.min(full.len())].to_string()
}

/// 分片目录：`<cache_dir>/assets/<前2位>/`。
fn shard_dir(cache_root: &std::path::Path, stem: &str) -> std::path::PathBuf {
    cache_root.join("assets").join(&stem[..2.min(stem.len())])
}

/// 分片内按 stem 查找已落盘文件（扩展名以嗅探结果为准，逐扩展名试探，含 bmp）。
fn find_cached_file(dir: &std::path::Path, stem: &str) -> Option<std::path::PathBuf> {
    for ext in ["png", "jpg", "gif", "webp", "svg", "avif", "ico", "bmp"] {
        let p = dir.join(format!("{}.{}", stem, ext));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// 文件新鲜度：mtime 在有效期内即命中。
fn is_file_fresh(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    let Ok(elapsed) = std::time::SystemTime::now().duration_since(mtime) else {
        return false;
    };
    elapsed.as_secs() < ASSET_TTL_SECS
}

/// 命中 touch：刷新 mtime 延长保鲜期。
fn touch_path(path: &std::path::Path) {
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = f.set_modified(std::time::SystemTime::now());
    }
}

/// 共享数据库句柄（生产为 `AppState.db`）。
pub(crate) type SharedDb = Arc<Mutex<crate::db::Database>>;

#[derive(Clone, Hash, PartialEq, Eq)]
enum AssetFlightKey {
    Static(PathBuf, Option<usize>, String, String),
    Dynamic(PathBuf, String),
}

struct AssetFlight;

fn asset_flights(
    ctx: &crate::CatalogContext,
) -> Arc<yezi_net::singleflight::Flights<AssetFlightKey, Result<PathBuf, String>>> {
    ctx.flights.get::<AssetFlight, _, _>()
}

/// 缓存根目录下已有数据库文件时打开连接，不存在返回空（测试注入路径用）。
#[cfg(test)]
fn open_asset_db(root: &std::path::Path) -> Option<crate::db::Database> {
    let path = root.join("yezi.db");
    if !path.is_file() {
        return None;
    }
    crate::db::Database::open(&path).ok()
}

/// 记录是否携带条件请求校验器。
fn has_validators(record: &crate::db::AssetCacheRecord) -> bool {
    record
        .etag
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
        || record
            .last_modified
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
}

/// 下载产物：字节与响应头校验器。
struct DownloadedAsset {
    bytes: Vec<u8>,
    etag: Option<String>,
    last_modified: Option<String>,
    content_type: String,
}

/// 条件请求结果：未修改或新字节。
enum ConditionalResult {
    NotModified,
    Fresh(DownloadedAsset),
}

/// 校验已落盘文件为有效图片（魔数校验；文件缺失/损坏返回 `None`）。
fn valid_cached_asset_path(path: &Path) -> Option<PathBuf> {
    crate::icons::read_valid_image_file(path).map(|_| path.to_path_buf())
}

/// 共享新鲜命中确认：文件新鲜且可读即 touch 并返回本地路径，否则 `None`
/// （损坏文件落空后走重新下载）。与 `find_cached_file`（按 stem 找文件）区分：本函数只做新鲜度门控。
fn find_cached(path: &Path) -> Option<PathBuf> {
    if !is_file_fresh(path) {
        return None;
    }
    let valid = valid_cached_asset_path(path)?;
    touch_path(&valid);
    Some(valid)
}

/// 阻塞文件 IO 卸到阻塞线程池；任务 panic 视为 `None`。
async fn blocking<T, F>(f: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(f).await.ok()
}

/// 单次获取的上下文：缓存根、可选数据库与规范化坐标。
struct AssetJob<'a> {
    root: &'a Path,
    assets: &'a Arc<AssetCacheState>,
    db: Option<&'a SharedDb>,
    trimmed: &'a str,
    normalized: &'a str,
    stem: &'a str,
    app: &'a str,
}

impl AssetJob<'_> {
    /// 短锁执行一次 DB 操作；无库或锁中毒返回 `None`。
    fn with_db<T>(&self, f: impl FnOnce(&crate::db::Database) -> T) -> Option<T> {
        let guard = self.db?.lock().ok()?;
        Some(f(&guard))
    }

    fn touch_app(&self, hash: &str) {
        if !self.app.is_empty() {
            self.with_db(|d| {
                let _ = d.touch_asset(hash, self.app);
            });
        }
    }

    /// 新鲜命中（阻塞线程池读盘校验 + touch）。
    async fn fresh_hit(&self, path: &Path) -> Option<PathBuf> {
        let path = path.to_path_buf();
        blocking(move || find_cached(&path)).await.flatten()
    }

    /// 旧盘文件兜底：可读即返回本地路径（可选先 touch 续期），否则返回错误。
    async fn cached_or_err(
        &self,
        path: Option<PathBuf>,
        touch: bool,
        reason: String,
    ) -> Result<PathBuf, String> {
        let read = match path {
            Some(p) => blocking(move || {
                if touch {
                    touch_path(&p);
                }
                valid_cached_asset_path(&p)
            })
            .await
            .flatten(),
            None => None,
        };
        read.ok_or(reason)
    }
}

/// 下载网关（生产入口，接受已解析的独立缓存根目录 `cache_dir`）。
pub async fn fetch_or_cache_asset_in_cache_dir(
    ctx: &crate::CatalogContext,
    cache_dir: &Path,
    db: &SharedDb,
    url: &str,
    app_id: &str,
) -> crate::AppResult<PathBuf> {
    fetch_or_cache_asset_with(ctx, cache_dir, Some(db), url, app_id).await
}

/// 下载网关（生产入口）：复用共享 `AppState.db`，缓存根为 `<data_dir>/cache`。
pub async fn fetch_or_cache_asset_inner(
    ctx: &crate::CatalogContext,
    data_dir: &Path,
    db: &SharedDb,
    url: &str,
    app_id: &str,
) -> crate::AppResult<PathBuf> {
    fetch_or_cache_asset_in_cache_dir(ctx, &data_dir.join("cache"), db, url, app_id).await
}

/// 下载网关（缓存根可注入，测试用）：根目录下已有 `yezi.db` 时本次调用只打开一次并全程复用。
#[cfg(test)]
pub(crate) async fn fetch_or_cache_asset_in(
    ctx: &crate::CatalogContext,
    root: &Path,
    url: &str,
    app_id: &str,
) -> crate::AppResult<PathBuf> {
    let db = open_asset_db(root).map(|d| Arc::new(Mutex::new(d)));
    fetch_or_cache_asset_with(ctx, &root.join("cache"), db.as_ref(), url, app_id).await
}

const DYNAMIC_BLOCKED_EXTS: &[&str] = &[
    "mp4", "webm", "mov", "avi", "mkv", "mp3", "wav", "ogg", "flac", "zip", "tar", "gz", "7z",
    "rar", "exe", "msi", "dmg", "pkg", "deb", "rpm", "apk", "iso", "pdf", "html", "htm",
];

fn is_shields_host(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str().map(|h| {
                h.eq_ignore_ascii_case("shields.io")
                    || h.to_ascii_lowercase().ends_with(".shields.io")
            })
        })
        .unwrap_or(false)
}

/// 是否为需要短时临时代理的动态徽章 URL（http(s) + 动态关键词 + 非黑名单后缀）。
fn is_dynamic_proxy_candidate(url: &str) -> bool {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        || !is_dynamic_asset_url(trimmed)
    {
        return false;
    }
    url_ext_allowed(trimmed)
        || (is_shields_host(trimmed)
            && url_path_ext(trimmed)
                .is_none_or(|ext| !DYNAMIC_BLOCKED_EXTS.contains(&ext.as_str())))
}

/// 下载网关内核：返回本地缓存绝对路径或错误。
pub(crate) async fn fetch_or_cache_asset_with(
    ctx: &crate::CatalogContext,
    root: &Path,
    db: Option<&SharedDb>,
    url: &str,
    app_id: &str,
) -> crate::AppResult<PathBuf> {
    let trimmed = url.trim();
    if is_dynamic_proxy_candidate(trimmed) {
        return fetch_dynamic_asset_inner(ctx, root, trimmed)
            .await
            .map_err(crate::AppError::from);
    }
    if !should_cache_asset(trimmed) {
        return Err(crate::AppError::invalid_input(format!(
            "资产地址不支持本地缓存: {}",
            trimmed
        )));
    }
    let normalized = normalize_asset_url(trimmed);
    let stem = cache_stem(&normalized);
    let job = AssetJob {
        root,
        assets: &ctx.assets,
        db,
        trimmed,
        normalized: &normalized,
        stem: &stem,
        app: app_id.trim(),
    };
    let key = AssetFlightKey::Static(
        root.to_owned(),
        db.map(|db| Arc::as_ptr(db) as usize),
        normalized.clone(),
        job.app.to_owned(),
    );
    asset_flights(ctx)
        .run(key, || fetch_asset_inner(&job))
        .await
        .as_ref()
        .clone()
        .map_err(crate::AppError::from)
}

/// 单次获取内核：命中复用、过期条件请求、未命中下载落盘。
async fn fetch_asset_inner(job: &AssetJob<'_>) -> Result<PathBuf, String> {
    let dir = shard_dir(job.root, job.stem);
    let existing = {
        let dir = dir.clone();
        let stem = job.stem.to_string();
        blocking(move || find_cached_file(&dir, &stem))
            .await
            .flatten()
    };
    let record: Option<crate::db::AssetCacheRecord> = job
        .with_db(|d| d.get_asset(job.normalized).ok().flatten())
        .flatten();
    let now = crate::now_secs();
    if let (Some(path), Some(rec)) = (existing.clone(), record) {
        if rec.expires_at > now {
            if let Some(hit) = job.fresh_hit(&path).await {
                job.touch_app(&rec.hash);
                return Ok(hit);
            }
        }
        if has_validators(&rec) {
            match fetch_remote_asset(
                job.normalized,
                rec.etag.as_deref(),
                rec.last_modified.as_deref(),
            )
            .await
            {
                Ok(ConditionalResult::NotModified) => {
                    let new_expires = crate::now_secs() + ASSET_TTL_SECS as i64;
                    job.with_db(|d| {
                        let _ = d.refresh_asset_revalidated(&rec.hash, new_expires);
                    });
                    return job
                        .cached_or_err(Some(path), true, "缓存资产文件已缺失".to_string())
                        .await;
                }
                Ok(ConditionalResult::Fresh(fresh)) => {
                    return store_fresh_asset(job, &dir, existing, fresh).await;
                }
                Err(reason) => {
                    // 离线/上游失败：过期旧文件仍优于报错。
                    return job.cached_or_err(Some(path), false, reason).await;
                }
            }
        } else if let Some(hit) = job.fresh_hit(&path).await {
            job.touch_app(&rec.hash);
            return Ok(hit);
        }
    } else if let Some(path) = existing.as_deref() {
        if let Some(hit) = job.fresh_hit(path).await {
            return Ok(hit);
        }
    }
    let fetched = match fetch_remote_asset(job.normalized, None, None).await {
        Ok(ConditionalResult::Fresh(fresh)) => fresh,
        Ok(ConditionalResult::NotModified) => {
            return job
                .cached_or_err(existing, false, "未修改且无本地缓存文件".to_string())
                .await;
        }
        Err(reason) => {
            return job.cached_or_err(existing, false, reason).await;
        }
    };
    store_fresh_asset(job, &dir, existing, fetched).await
}

fn dynamic_cache_key(root: &Path, normalized: &str) -> String {
    format!("{}|{}", root.to_string_lossy(), normalized)
}

fn dynamic_cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join(DYNAMIC_ASSETS_SUBDIR)
}

async fn remove_stale_dynamic_files(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let _ = blocking(move || {
        for path in paths {
            let _ = std::fs::remove_file(path);
        }
    })
    .await;
}

async fn lookup_valid_dynamic_asset(assets: &AssetCacheState, cache_key: &str) -> Option<PathBuf> {
    let now = crate::now_secs();
    let (hit, expired_path) = if let Ok(mut guard) = assets.dynamic.lock() {
        guard.get(cache_key, now)
    } else {
        (None, None)
    };
    if let Some(stale) = expired_path {
        remove_stale_dynamic_files(vec![stale]).await;
    }
    let path = hit?;
    let valid_path = path.clone();
    if blocking(move || valid_cached_asset_path(&valid_path))
        .await
        .flatten()
        .is_some()
    {
        return Some(path);
    }
    if let Ok(mut guard) = assets.dynamic.lock() {
        guard.remove_entry(cache_key);
    }
    None
}

/// 动态徽章短时代理：5 分钟 TTL、256 条 / 8 MiB 有界、同键单飞去重，
/// 临时写入 `<data_dir>/cache/assets-dynamic/`，绝不写入 `asset_cache` SQLite 表或 30 天持久目录。
async fn fetch_dynamic_asset_inner(
    ctx: &crate::CatalogContext,
    root: &Path,
    url: &str,
) -> Result<PathBuf, String> {
    let normalized = normalize_asset_url(url);
    let cache_key = dynamic_cache_key(root, &normalized);
    if let Some(path) = lookup_valid_dynamic_asset(&ctx.assets, &cache_key).await {
        return Ok(path);
    }

    let stem = cache_stem(&normalized);
    let key = AssetFlightKey::Dynamic(root.to_owned(), normalized);
    let url_owned = url.to_string();
    let cache_key_owned = cache_key;
    let dynamic_dir = dynamic_cache_dir(root);
    let stem_owned = stem;

    asset_flights(ctx)
        .run(key, || async move {
            let assets = ctx.assets.clone();
            if let Some(path) = lookup_valid_dynamic_asset(&assets, &cache_key_owned).await {
                return Ok(path);
            }

            let fetched = match fetch_remote_asset(&url_owned, None, None).await {
                Ok(ConditionalResult::Fresh(fresh)) => fresh,
                Ok(ConditionalResult::NotModified) => {
                    return Err("动态资产未修改且无可用临时缓存".to_string());
                }
                Err(reason) => return Err(reason),
            };
            if !is_valid_image(&fetched.bytes) {
                return Err(format!("响应内容不是有效图片格式 ({})", url_owned));
            }
            let ext = resolve_asset_ext(&fetched);
            let final_path = dynamic_dir.join(format!("{}.{}", stem_owned, ext));
            let size_bytes = fetched.bytes.len();
            let bytes = fetched.bytes;
            let dir_for_write = dynamic_dir.clone();
            let final_for_write = final_path.clone();
            let stem_for_write = stem_owned.clone();
            let persisted = blocking(move || {
                let _publication = assets
                    .dynamic_publication
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                write_bytes_atomic(
                    &dir_for_write,
                    "tmp",
                    &bytes,
                    &final_for_write,
                    &stem_for_write,
                )?;
                let stale_paths = assets
                    .dynamic
                    .lock()
                    .ok()
                    .map_or_else(Vec::new, |mut cache| {
                        cache.insert(
                            cache_key_owned,
                            final_for_write.clone(),
                            size_bytes,
                            crate::now_secs(),
                        )
                    });
                Ok::<_, String>((final_for_write, stale_paths))
            })
            .await;
            let (saved_path, stale_paths) = match persisted {
                Some(Ok(value)) => value,
                Some(Err(err)) => return Err(err),
                None => return Err("动态资产写盘任务失败".to_string()),
            };
            remove_stale_dynamic_files(stale_paths).await;
            Ok(saved_path)
        })
        .await
        .as_ref()
        .clone()
}

/// 新字节校验落盘并同步数据库记录，返回本地文件路径。
/// 文件写入在阻塞线程池执行，DB 只在落盘后短锁写入一次。
async fn store_fresh_asset(
    job: &AssetJob<'_>,
    dir: &Path,
    existing: Option<PathBuf>,
    fresh: DownloadedAsset,
) -> Result<PathBuf, String> {
    if !is_valid_image(&fresh.bytes) {
        return job
            .cached_or_err(
                existing,
                false,
                format!("响应内容不是有效图片格式 ({})", job.trimmed),
            )
            .await;
    }
    let ext = resolve_asset_ext(&fresh);
    let final_path = dir.join(format!("{}.{}", job.stem, ext));
    let content_type = if fresh.content_type.trim().is_empty() {
        sniff_asset_mime(&fresh.bytes)
            .unwrap_or("image/png")
            .to_string()
    } else {
        fresh.content_type
    };
    let size = fresh.bytes.len();
    let assets = job.assets.clone();
    let persisted = {
        let root = job.root.to_path_buf();
        let stem = job.stem.to_string();
        let bytes = fresh.bytes;
        let final_buf = final_path.clone();
        let db = job.db.cloned();
        let url = job.normalized.to_owned();
        let app_id = job.app.to_owned();
        blocking(move || {
            let _publication = assets.publication.lock().unwrap_or_else(|e| e.into_inner());
            persist_asset_bytes(&root, &bytes, &final_buf, &stem)?;
            if let Some(old) = existing {
                if old != final_buf {
                    let _ = std::fs::remove_file(&old);
                }
            }
            if let Some(db) = db.as_ref().and_then(|db| db.lock().ok()) {
                let expires_at = crate::now_secs() + ASSET_TTL_SECS as i64;
                if let Ok(saved) = db.save_asset(
                    &url,
                    &content_type,
                    size as i64,
                    fresh.etag.as_deref(),
                    fresh.last_modified.as_deref(),
                    expires_at,
                ) {
                    if !app_id.is_empty() {
                        let _ = db.touch_asset(&saved.hash, &app_id);
                    }
                }
            }
            Ok::<_, String>(final_buf)
        })
        .await
    };
    let saved_path = match persisted {
        Some(Ok(path)) => path,
        Some(Err(e)) => return Err(e),
        None => return Err("资产写盘任务失败".to_string()),
    };
    if job.assets.quota.record(size as u64) {
        if let Some(db) = job.db {
            spawn_asset_quota_prune(job.assets.clone(), Arc::clone(db), job.root.join("assets"));
        }
    }
    Ok(saved_path)
}

/// Three phases: disk scan, one DB transaction, and generation-checked deletion.
pub fn prune_static_assets(
    ctx: &crate::CatalogContext,
    assets_dir: &Path,
    plan: impl FnOnce(&[crate::db::cache::AssetFile]) -> Option<crate::db::cache::AssetEviction>,
) {
    prune_static_assets_with(
        &ctx.assets,
        assets_dir,
        plan,
        crate::db::cache::remove_evicted_assets,
    );
}

fn prune_static_assets_with(
    assets: &AssetCacheState,
    assets_dir: &Path,
    plan: impl FnOnce(&[crate::db::cache::AssetFile]) -> Option<crate::db::cache::AssetEviction>,
    remove: impl FnOnce(
        &Path,
        Vec<crate::db::cache::AssetFile>,
    ) -> (usize, Vec<crate::db::cache::AssetFile>),
) {
    use crate::db::cache::scan_asset_files;
    let _publication = assets.publication.lock().unwrap_or_else(|e| e.into_inner());
    let scanned = scan_asset_files(assets_dir);
    let Some(plan) = plan(&scanned) else {
        return;
    };
    let key = assets_dir
        .canonicalize()
        .unwrap_or_else(|_| assets_dir.to_owned());
    let mut files = assets
        .retry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key)
        .unwrap_or_default();
    files.extend(plan.files);
    let mut seen = std::collections::HashSet::new();
    files.retain(|file| seen.insert(file.clone()));
    let (_, retry) = remove(assets_dir, files);
    if !retry.is_empty() {
        assets
            .retry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, retry);
    }
}

/// The worker performs blocking disk IO; only the planning phase holds the DB mutex.
fn spawn_asset_quota_prune(
    assets: Arc<AssetCacheState>,
    db: SharedDb,
    assets_dir: std::path::PathBuf,
) {
    let work = move || {
        prune_static_assets_with(
            &assets,
            &assets_dir,
            |scanned| {
                db.lock()
                    .ok()?
                    .plan_asset_quota_lru(&assets_dir, scanned)
                    .ok()
            },
            crate::db::cache::remove_evicted_assets,
        );
    };
    if let (Some(signals), Ok(handle)) = (
        crate::RuntimeSignals::scoped(),
        tokio::runtime::Handle::try_current(),
    ) {
        signals.tasks().spawn_blocking_background(&handle, work);
    }
}

/// 读取响应头文本值（去空白，空值视为缺失）。
fn header_text(
    headers: &reqwest::header::HeaderMap,
    name: reqwest::header::HeaderName,
) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 条件下载：携带校验器，未修改返回空，成功返回字节与响应头。
/// 无扩展名地址在读取响应体前按 `Content-Type` 拒绝非图片；`Content-Length` 超限与
/// 流式累积超限同样在缓冲前中断。
async fn fetch_remote_asset(
    download_url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<ConditionalResult, String> {
    use yezi_net::executor::{send, BodyMode, HttpError};
    let client = crate::forge::http::new_icon_client()
        .or_else(|_| crate::proxy::fallback_client(&crate::proxy::current_proxy_snapshot(), &[]))?;
    let mut request = client
        .get(download_url)
        .headers(crate::forge::http::icon_headers());
    if let Some(value) = etag.map(str::trim).filter(|s| !s.is_empty()) {
        request = request.header(reqwest::header::IF_NONE_MATCH, value);
    }
    if let Some(value) = last_modified.map(str::trim).filter(|s| !s.is_empty()) {
        request = request.header(reqwest::header::IF_MODIFIED_SINCE, value);
    }
    let check_content_type = crate::icons::infer_ext_from_url(download_url).is_none();
    let valid_type = |headers: &reqwest::header::HeaderMap| {
        !check_content_type
            || header_text(headers, reqwest::header::CONTENT_TYPE)
                .is_none_or(|ctype| is_image_content_type(&ctype))
    };
    let resp = send(
        request,
        yezi_net::client_registry::api_request_timeout(),
        MAX_ASSET_BYTES,
        |r| {
            if r.status().is_success() && valid_type(r.headers()) {
                BodyMode::RejectOverflow
            } else {
                BodyMode::Skip
            }
        },
    )
    .await
    .map_err(|e| match e {
        HttpError::TooLarge => "asset too large".to_string(),
        e => e.to_string(),
    })?;
    if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(ConditionalResult::NotModified);
    }
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    if !valid_type(resp.headers()) {
        return Err("non-image content-type".to_string());
    }
    let content_type_new =
        header_text(resp.headers(), reqwest::header::CONTENT_TYPE).unwrap_or_default();
    let etag_new = header_text(resp.headers(), reqwest::header::ETAG);
    let last_modified_new = header_text(resp.headers(), reqwest::header::LAST_MODIFIED);
    let buf = resp.body;
    if buf.is_empty() {
        return Err("empty body".to_string());
    }
    Ok(ConditionalResult::Fresh(DownloadedAsset {
        bytes: buf,
        etag: etag_new,
        last_modified: last_modified_new,
        content_type: content_type_new,
    }))
}

/// 原子落盘：先写进程内唯一临时文件再 rename 入目标路径，避免并发写碰撞。
fn write_bytes_atomic(
    tmp_dir: &Path,
    tmp_ext: &str,
    bytes: &[u8],
    final_path: &Path,
    stem: &str,
) -> Result<(), String> {
    static TEMP_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    std::fs::create_dir_all(tmp_dir).map_err(|e| e.to_string())?;
    if let Some(parent) = final_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let nonce = TEMP_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = tmp_dir.join(format!(
        "{}.{}-{}.{}",
        stem,
        std::process::id(),
        nonce,
        tmp_ext
    ));
    std::fs::write(&tmp_path, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp_path, final_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        e.to_string()
    })?;
    Ok(())
}

/// 原子落盘到持久缓存分片目录。
fn persist_asset_bytes(
    cache_root: &std::path::Path,
    bytes: &[u8],
    final_path: &std::path::Path,
    stem: &str,
) -> Result<(), String> {
    let tmp_dir = cache_root.join("tmp");
    write_bytes_atomic(&tmp_dir, "part", bytes, final_path, stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_slow_deletion_does_not_hold_db_and_failed_file_is_retried_below_quota() {
        let ctx = crate::CatalogContext::default();
        let root = tempfile::tempdir().unwrap();
        let db = Mutex::new(crate::db::Database::open_in_memory().unwrap());
        let url = "https://example.com/old.png";
        let new_url = "https://example.com/fresh.png";
        let old = {
            let db = db.lock().unwrap();
            db.set_setting("asset_cache_max_files", "1").unwrap();
            let old = db
                .save_asset(url, "image/png", 1, None, None, i64::MAX)
                .unwrap();
            db.exec_write("UPDATE asset_cache SET last_used=0", [])
                .unwrap();
            db.save_asset(new_url, "image/png", 1, None, None, i64::MAX)
                .unwrap();
            old
        };
        let path = root.path().join(&old.local_path);
        let assets = root.path().join("cache/assets");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
        let decide = |scanned: &[crate::db::cache::AssetFile]| {
            db.lock()
                .unwrap()
                .plan_asset_quota_lru(&assets, scanned)
                .ok()
        };
        prune_static_assets_with(&ctx.assets, &assets, decide, |_, files| {
            // Inject a failed unlink. Other reads must succeed while cleanup is underway.
            assert!(db.try_lock().unwrap().get_asset(url).unwrap().is_none());
            assert!(path.is_file());
            assert_eq!(files.len(), 1);
            (0, files)
        });

        assert!(path.is_file());
        let scanned = crate::db::cache::scan_asset_files(&assets);
        assert!(decide(&scanned).unwrap().files.is_empty());
        prune_static_assets(&ctx, &assets, decide);
        assert!(!path.is_file());
        assert!(db.lock().unwrap().get_asset(new_url).unwrap().is_some());
    }

    #[test]
    fn normalize_keeps_direct_url() {
        // 全链已直链：规范地址对直链恒等透传。
        assert_eq!(
            normalize_asset_url("https://raw.githubusercontent.com/o/r/main/a.png"),
            "https://raw.githubusercontent.com/o/r/main/a.png"
        );
        assert_eq!(
            normalize_asset_url("https://example.com/a.png"),
            "https://example.com/a.png"
        );
    }

    #[test]
    fn dynamic_urls_are_not_candidates() {
        assert!(!should_cache_asset(
            "https://img.shields.io/badge/x-y-green"
        ));
        assert!(!should_cache_asset(
            "https://camo.githubusercontent.com/abc"
        ));
        assert!(!should_cache_asset("https://example.com/badge.svg"));
        assert!(!should_cache_asset(
            "https://github.com/o/r/actions/workflows/ci.yml/badge.svg"
        ));
    }

    #[test]
    fn whitelist_gates_candidates() {
        assert!(should_cache_asset("https://example.com/a.png"));
        assert!(should_cache_asset(
            "https://raw.githubusercontent.com/o/r/main/a.avif"
        ));
        assert!(should_cache_asset("https://example.com/a.bmp"));
        assert!(should_cache_asset("https://example.com/a.apng"));
        assert!(!should_cache_asset("https://example.com/a.mp4"));
        assert!(should_cache_asset("https://example.com/noext"));
        assert!(should_cache_asset(
            "https://github.com/user-attachments/assets/56af271c-949d-454c-a3ea-16188c063414"
        ));
        assert!(!should_cache_asset("data:image/png;base64,xx"));
    }

    #[test]
    fn magic_accepts_whitelist_rejects_html() {
        assert!(is_valid_image(b"\x89PNG\r\n\x1a\nxxxxxxxx"));
        assert!(is_valid_image(b"\xff\xd8\xff\x00\x11"));
        assert!(is_valid_image(b"<svg></svg>"));
        assert!(is_valid_image(b"BM12345678"));
        assert!(!is_valid_image(b"<!DOCTYPE html><html>404</html>"));
        assert!(!is_valid_image(b""));
    }

    /// 本地图片服务：按路径回 PNG / GIF。
    async fn serve_images() -> crate::test_support::TestServer {
        use crate::test_support::{serve, Reply};
        serve(|req| {
            if req.starts_with("GET /demo.gif") {
                Reply::ok(&b"GIF89a\x01\x00\x01\x00\x00\x00\x00;"[..])
                    .header("Content-Type", "image/gif")
            } else {
                Reply::ok(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR"[..])
                    .header("Content-Type", "image/png")
            }
        })
        .await
    }

    #[test]
    fn a_badge_budget_never_evicts_another_catalogs_file() {
        let left = crate::CatalogContext::default();
        let right = crate::CatalogContext::default();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("right.svg");
        std::fs::write(&path, b"<svg/>").unwrap();
        let now = crate::now_secs();
        right
            .assets
            .dynamic
            .lock()
            .unwrap()
            .insert("same-url".into(), path.clone(), 64, now);
        let mut a = left.assets.dynamic.lock().unwrap();
        for i in 0..=DYNAMIC_ASSET_MAX_ENTRIES {
            let removed = a.insert(
                format!("fixture-{i}"),
                root.path().join(format!("left-{i}.svg")),
                64,
                now,
            );
            assert!(!removed.contains(&path));
        }
        assert!(path.is_file());
        assert_eq!(
            right.assets.dynamic.lock().unwrap().get("same-url", now).0,
            Some(path)
        );
    }

    #[tokio::test]
    async fn fetch_returns_local_path_on_store_and_cache_hit() {
        let ctx = crate::CatalogContext::default();
        let root = tempfile::tempdir().unwrap();
        let server = serve_images().await;
        let png = format!("{}/demo.png", server.base);
        let gif = format!("{}/demo.gif", server.base);

        let first = fetch_or_cache_asset_in(&ctx, root.path(), &png, "o/r")
            .await
            .unwrap();
        assert!(first.is_file(), "{:?}", first);
        assert_eq!(first.extension().and_then(|e| e.to_str()), Some("png"));
        let gif_path = fetch_or_cache_asset_in(&ctx, root.path(), &gif, "o/r")
            .await
            .unwrap();
        assert!(gif_path.is_file(), "{:?}", gif_path);
        assert_eq!(gif_path.extension().and_then(|e| e.to_str()), Some("gif"));
        let after_store = server.hits();

        // 30 天内二次命中：读盘校验并返回同一本地路径，零网络。
        let second = fetch_or_cache_asset_in(&ctx, root.path(), &png, "o/r")
            .await
            .unwrap();
        assert_eq!(second, first);
        assert_eq!(server.hits(), after_store);
    }

    #[tokio::test]
    async fn shared_db_records_asset_and_serves_hits_without_network() {
        let ctx = crate::CatalogContext::default();
        let root = tempfile::tempdir().unwrap();
        let server = serve_images().await;
        let png = format!("{}/shared.png", server.base);
        let db: SharedDb = Arc::new(Mutex::new(crate::db::Database::open_in_memory().unwrap()));

        let first = fetch_or_cache_asset_with(&ctx, root.path(), Some(&db), &png, "o/r")
            .await
            .unwrap();
        assert!(first.is_file(), "{:?}", first);
        let rec = db
            .lock()
            .unwrap()
            .get_asset(&png)
            .unwrap()
            .expect("record saved");
        assert_eq!(rec.content_type, "image/png");
        let after_store = server.hits();

        let second = fetch_or_cache_asset_with(&ctx, root.path(), Some(&db), &png, "o/r")
            .await
            .unwrap();
        assert_eq!(second, first);
        assert_eq!(server.hits(), after_store);
        let touched = db.lock().unwrap().get_asset(&png).unwrap().unwrap();
        assert!(
            touched.hits > rec.hits,
            "cache hit touches the shared record"
        );
    }

    #[tokio::test]
    async fn extensionless_non_image_is_rejected_with_single_get() {
        let ctx = crate::CatalogContext::default();
        use crate::test_support::{serve, Reply};
        let root = tempfile::tempdir().unwrap();
        let server = serve(|_| {
            Reply::ok(&b"<!DOCTYPE html><html></html>"[..]).header("Content-Type", "text/html")
        })
        .await;
        let url = format!("{}/user-attachments/assets/abc", server.base);
        assert!(fetch_or_cache_asset_in(&ctx, root.path(), &url, "")
            .await
            .is_err());
        let reqs = server.requests();
        assert_eq!(reqs.len(), 1, "no HEAD preflight");
        assert!(reqs[0].starts_with("GET "), "{}", reqs[0]);
    }

    #[tokio::test]
    async fn concurrent_requests_share_one_download_and_then_use_cache() {
        let ctx = crate::CatalogContext::default();
        let root = tempfile::tempdir().unwrap();
        let server = serve_images().await;
        let png = format!("{}/flight.png", server.base);
        let (a, b) = tokio::join!(
            fetch_or_cache_asset_in(&ctx, root.path(), &png, ""),
            fetch_or_cache_asset_in(&ctx, root.path(), &png, "")
        );
        let a = a.unwrap();
        let b = b.unwrap();
        assert_eq!(a, b);
        assert!(a.is_file());
        assert_eq!(server.hits(), 1);
        assert_eq!(
            fetch_or_cache_asset_in(&ctx, root.path(), &png, "")
                .await
                .unwrap(),
            a
        );
        assert_eq!(server.hits(), 1);
    }

    #[tokio::test]
    async fn dynamic_urls_use_ephemeral_proxy_without_db_or_persistent_cache_and_failed_error() {
        let ctx = crate::CatalogContext::default();
        use crate::test_support::{serve, Reply};
        let root = tempfile::tempdir().unwrap();
        let db: SharedDb = Arc::new(Mutex::new(crate::db::Database::open_in_memory().unwrap()));
        let server = serve(|req| {
            if req.starts_with("GET /badge/YeZi-demo-111111") {
                Reply::ok(&b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"[..])
                    .header("Content-Type", "image/svg+xml")
            } else {
                Reply::ok(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR"[..])
                    .header("Content-Type", "image/png")
            }
        })
        .await;

        // 1. 无后缀动态徽章（如 img.shields.io/badge/...）返回 SVG 并落入 cache/assets-dynamic/
        let svg_badge = format!("{}/badge/YeZi-demo-111111?style=flat", server.base);
        let first_svg = fetch_or_cache_asset_inner(&ctx, root.path(), &db, &svg_badge, "acme/demo")
            .await
            .unwrap();
        assert!(first_svg.is_file(), "{:?}", first_svg);
        assert_eq!(first_svg.extension().and_then(|e| e.to_str()), Some("svg"));
        assert!(
            first_svg.starts_with(root.path().join("cache").join(DYNAMIC_ASSETS_SUBDIR)),
            "{:?}",
            first_svg
        );
        assert_eq!(server.hits(), 1);

        // 2. 带 .png 后缀动态徽章并发请求仅触发 1 次上游（单飞去重）
        let png_badge = format!("{}/badge/x-y-green.png", server.base);
        let (p1, p2) = tokio::join!(
            fetch_or_cache_asset_inner(&ctx, root.path(), &db, &png_badge, "acme/demo"),
            fetch_or_cache_asset_inner(&ctx, root.path(), &db, &png_badge, "acme/demo")
        );
        let p1 = p1.unwrap();
        let p2 = p2.unwrap();
        assert_eq!(p1, p2);
        assert_eq!(p1.extension().and_then(|e| e.to_str()), Some("png"));
        assert_eq!(server.hits(), 2);

        // 3. 5 分钟 TTL 内二次请求零上游命中，且绝不写入 cache/assets/ 或 SQLite asset_cache 表
        let second_svg =
            fetch_or_cache_asset_inner(&ctx, root.path(), &db, &svg_badge, "acme/demo")
                .await
                .unwrap();
        assert_eq!(second_svg, first_svg);
        assert_eq!(server.hits(), 2);
        assert!(!root.path().join("cache").join("assets").exists());
        assert!(db.lock().unwrap().get_asset(&svg_badge).unwrap().is_none());
        assert!(db.lock().unwrap().get_asset(&png_badge).unwrap().is_none());

        // 4. 非白名单扩展名的动态 URL、普通死链、动态死链均返回错误
        let bad_ext_badge = format!("{}/badge/video.mp4", server.base);
        assert!(
            fetch_or_cache_asset_inner(&ctx, root.path(), &db, &bad_ext_badge, "")
                .await
                .is_err()
        );
        let dead = format!("http://{}/gone.png", crate::test_support::dead_addr());
        assert!(fetch_or_cache_asset_in(&ctx, root.path(), &dead, "")
            .await
            .is_err());
        let dead_badge = format!("http://{}/badge/gone.svg", crate::test_support::dead_addr());
        assert!(fetch_or_cache_asset_in(&ctx, root.path(), &dead_badge, "")
            .await
            .is_err());

        purge_dynamic_asset_dir(&ctx, root.path());
        assert!(!first_svg.exists());
    }

    #[tokio::test]
    async fn deferred_startup_cleanup_keeps_the_badge_already_served_to_the_first_view() {
        let ctx = crate::CatalogContext::default();
        use crate::test_support::{serve, Reply};
        use std::time::{Duration, SystemTime};
        let root = tempfile::tempdir().unwrap();
        let cache_dir = root.path().join("cache");
        let server = serve(|_| {
            Reply::ok(b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec())
                .header("Content-Type", "image/svg+xml")
        })
        .await;
        let startup = SystemTime::now();
        let url = format!("{}/badge/first-view.svg", server.base);
        let active = fetch_or_cache_asset_with(&ctx, &cache_dir, None, &url, "")
            .await
            .unwrap();
        let old = active.with_file_name("old.svg");
        std::fs::write(&old, b"<svg/>").unwrap();
        // Even coarse file timestamps must not make the live path look orphaned.
        for path in [&active, &old] {
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(startup - Duration::from_secs(60))
                .unwrap();
        }

        prune_startup_dynamic_assets(&ctx, &cache_dir, startup);
        assert!(!old.exists());
        assert!(active.exists());
        assert_eq!(
            fetch_or_cache_asset_with(&ctx, &cache_dir, None, &url, "")
                .await
                .unwrap(),
            active
        );
        assert_eq!(server.hits(), 1);
        purge_dynamic_asset_dir_in_cache_dir(&ctx, &cache_dir);
    }

    #[test]
    fn dynamic_proxy_candidate_accepts_dotted_badges_and_rejects_blocked_exts() {
        assert!(is_dynamic_proxy_candidate(
            "https://img.shields.io/badge/YeZi-vercel%2Fnext.js-111111?style=flat"
        ));
        assert!(is_dynamic_proxy_candidate(
            "https://img.shields.io/badge/v-1.0.0-blue"
        ));
        assert!(is_dynamic_proxy_candidate(
            "https://img.shields.io/github/v/release/vercel/next.js"
        ));
        assert!(!is_dynamic_proxy_candidate(
            "https://img.shields.io/badge/video.mp4"
        ));
        assert!(!is_dynamic_proxy_candidate(
            "https://example.com/badge/video.mp4"
        ));
    }

    #[tokio::test]
    async fn dynamic_proxy_supports_dotted_repo_and_version_badges() {
        let ctx = crate::CatalogContext::default();
        use crate::test_support::{serve, Reply};
        let root = tempfile::tempdir().unwrap();
        let db: SharedDb = Arc::new(Mutex::new(crate::db::Database::open_in_memory().unwrap()));
        let server = serve(|_| {
            Reply::ok(&b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"[..])
                .header("Content-Type", "image/svg+xml")
        })
        .await;

        for path in [
            "/badge/YeZi-vercel%2Fnext.js-111111?style=flat",
            "/badge/v-1.0.0-blue",
        ] {
            let url = format!("{}{}", server.base, path);
            let cached = fetch_or_cache_asset_inner(&ctx, root.path(), &db, &url, "vercel/next.js")
                .await
                .unwrap();
            assert!(cached.is_file(), "{:?}", cached);
            assert!(
                cached.starts_with(root.path().join("cache").join(DYNAMIC_ASSETS_SUBDIR)),
                "{:?}",
                cached
            );
        }
        assert_eq!(server.hits(), 2);
        purge_dynamic_asset_dir(&ctx, root.path());
    }

    #[test]
    fn dynamic_asset_cache_enforces_ttl_entry_byte_bounds_and_purge() {
        let root = tempfile::tempdir().unwrap();
        let dyn_dir = dynamic_cache_dir(root.path());
        std::fs::create_dir_all(&dyn_dir).unwrap();

        let mut cache = DynamicAssetCache::default();
        let p_old = dyn_dir.join("old.svg");
        std::fs::write(&p_old, b"<svg/>").unwrap();
        assert!(cache
            .insert("k_old".to_string(), p_old.clone(), 6, 100)
            .is_empty());

        // TTL 未过期命中，过期后失效并返回待删路径
        assert_eq!(
            cache.get("k_old", 100 + DYNAMIC_ASSET_TTL_SECS - 1),
            (Some(p_old.clone()), None)
        );
        assert_eq!(
            cache.get("k_old", 100 + DYNAMIC_ASSET_TTL_SECS),
            (None, Some(p_old))
        );

        // 条目上限 256：写满后第 257 条 FIFO 淘汰第 1 条
        let p_first = dyn_dir.join("e0.svg");
        std::fs::write(&p_first, b"<svg/>").unwrap();
        cache.insert("k_0".to_string(), p_first.clone(), 10, 200);
        for i in 1..DYNAMIC_ASSET_MAX_ENTRIES {
            let p = dyn_dir.join(format!("e{i}.svg"));
            cache.insert(format!("k_{i}"), p, 10, 200);
        }
        let p_overflow = dyn_dir.join("e_over.svg");
        let evicted = cache.insert("k_over".to_string(), p_overflow, 10, 200);
        assert_eq!(evicted, vec![p_first]);
        assert_eq!(cache.entries.len(), DYNAMIC_ASSET_MAX_ENTRIES);

        // 字节上限 8 MiB：大条目写入触发旧条目淘汰
        let mut byte_cache = DynamicAssetCache::default();
        let p_a = dyn_dir.join("a.png");
        let p_b = dyn_dir.join("b.png");
        byte_cache.insert("a".to_string(), p_a.clone(), 5 * 1024 * 1024, 300);
        let byte_evicted = byte_cache.insert("b".to_string(), p_b.clone(), 4 * 1024 * 1024, 301);
        assert_eq!(byte_evicted, vec![p_a]);
        assert_eq!(byte_cache.total_bytes, 4 * 1024 * 1024);
        assert_eq!(byte_cache.get("b", 302), (Some(p_b), None));
    }

    #[test]
    fn cache_stem_is_stable_and_sharded() {
        let a = cache_stem("https://example.com/a.png");
        let b = cache_stem("https://example.com/a.png");
        assert_eq!(a, b);
        assert_eq!(a.len(), 16);
        assert!(shard_dir(std::path::Path::new("x"), &a).ends_with(&a[..2]));
    }

    #[test]
    fn concurrent_persist_asset_bytes_uses_unique_part_files_without_collision() {
        let root = tempfile::tempdir().unwrap();
        let cache_root = root.path().join("cache");
        let final_path = cache_root.join("assets").join("ab").join("ab12.png");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(4));
        let mut handles = Vec::new();
        for i in 0..4u8 {
            let root_buf = cache_root.clone();
            let final_buf = final_path.clone();
            let b = std::sync::Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                b.wait();
                persist_asset_bytes(&root_buf, &[i; 64], &final_buf, "ab12")
            }));
        }
        let mut ok_count = 0usize;
        for h in handles {
            if h.join().unwrap().is_ok() {
                ok_count += 1;
            }
        }
        assert!(ok_count >= 1);
        let written = std::fs::read(&final_path).unwrap();
        assert_eq!(written.len(), 64);
        assert!(written.iter().all(|&b| b == written[0]), "no torn writes");
        // No leftover .part temp files in cache/tmp.
        let tmp_entries: Vec<_> = std::fs::read_dir(root.path().join("cache").join("tmp"))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert!(
            tmp_entries.is_empty(),
            "leftover .part files: {:?}",
            tmp_entries
        );
    }
}
