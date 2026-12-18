use super::cycle::{hash_icon_filename, is_icon_fresh, owner_repo_for_new_cycle};
use super::image_sniff::{detect_image_mime, infer_ext_from_url, is_valid_image, mime_to_ext};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// 落盘扩展名全集（读侧兜底 + 写侧残留清理用）。
pub(crate) const KNOWN_ICON_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "svg", "ico", "avif", "apng", "bmp",
];

/// 图标 persist/read 坐标束：`url` 为备选 Logo 真地址，`ext` 为 URL 后缀暂定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IconRef<'a> {
    pub url: &'a str,
    pub ext: &'a str,
}

impl<'a> IconRef<'a> {
    pub(crate) fn new(url: &'a str, ext: &'a str) -> Self {
        Self { url, ext }
    }
}

/// 标准字母表、要求规范填充；放宽尾随位以兼容非规范编码器产出的 data URI。
const DATA_URI_BASE64: base64::engine::GeneralPurpose = base64::engine::GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    base64::engine::GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

/// 解码标准 Base64 字符串（忽略 ASCII 空白，仅用于验证/落盘入站 `data:image/` URI）。
pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let cleaned: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    DATA_URI_BASE64
        .decode(cleaned)
        .map_err(|e| format!("无效的 base64: {e}"))
}

/// 解码并验图 `data:image/<mime>;base64,<payload>` URI。
pub(crate) fn decode_image_data_uri(uri: &str) -> Result<Vec<u8>, String> {
    let trimmed = uri.trim();
    if !trimmed
        .get(..11)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:image/"))
    {
        return Err("图标 data URI 不是图片".to_string());
    }
    let Some(comma) = trimmed.find(',') else {
        return Err("图标 data URI 缺少载荷分隔符".to_string());
    };
    let meta = &trimmed[..comma];
    if !meta.to_ascii_lowercase().ends_with(";base64") {
        return Err("图标 data URI 仅支持 base64 编码".to_string());
    }
    let bytes = base64_decode(&trimmed[comma + 1..])?;
    if bytes.is_empty() || !is_valid_image(&bytes) {
        return Err("图标 data URI 不是有效图片格式".to_string());
    }
    Ok(bytes)
}

/// 图标文件 7 天新鲜度（mtime 口径；图标通道禁用 ETag 查表）。
pub(crate) fn is_icon_file_fresh(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    let Ok(elapsed) = std::time::SystemTime::now().duration_since(mtime) else {
        return false;
    };
    elapsed.as_secs() < (super::cycle::ICON_TTL_SECS as u64)
}

/// 有效图片文件读取唯一落点：存在 + 可读 + 非空 + 合法图片才返回字节。
pub(crate) fn read_valid_image_file(path: &std::path::Path) -> Option<Vec<u8>> {
    if !path.is_file() {
        return None;
    }
    std::fs::read(path)
        .ok()
        .filter(|b| !b.is_empty() && is_valid_image(b))
}

/// hash 候选文件名唯一构造：`sha256(url)[0:16].{inferred_ext}` + `KNOWN_ICON_EXTS` 全后缀兜底。
pub(crate) fn hash_icon_candidate_filenames(icon: &IconRef<'_>) -> Vec<String> {
    let url = icon.url.trim();
    if url.is_empty() {
        return Vec::new();
    }
    let full = crate::sha256_digest_hex(url.as_bytes());
    let hash_stem = &full[..16.min(full.len())];
    let mut out: Vec<String> = Vec::with_capacity(KNOWN_ICON_EXTS.len() + 1);
    out.push(format!("{}.{}", hash_stem, icon.ext));
    for ext in KNOWN_ICON_EXTS {
        if *ext == icon.ext {
            continue;
        }
        out.push(format!("{}.{}", hash_stem, ext));
    }
    out
}

/// 按图标 URL 扫描 `icons/` 下的哈希候选文件，命中有效图片即返回 `(path, filename)`。
pub(crate) fn find_cached_icon_by_url(icons_dir: &Path, url: &str) -> Option<(PathBuf, String)> {
    let url_trimmed = url.trim();
    if url_trimmed.is_empty() {
        return None;
    }
    let ext = infer_ext_from_url(url_trimmed).unwrap_or("png");
    let icon_ref = IconRef::new(url_trimmed, ext);
    for fname in hash_icon_candidate_filenames(&icon_ref) {
        let p = icons_dir.join(&fname);
        if read_valid_image_file(&p).is_some() {
            return Some((p, fname));
        }
    }
    None
}

/// 读取磁盘上已存在的有效图标路径（不限 7 天新鲜度，供网络波动/离线 SWR 兜底与自愈使用）。
pub(super) fn read_any_cached_icon_file(
    icons_dir: &Path,
    icon: &IconRef<'_>,
    noncatalog_cycle: Option<&crate::db::AppIconCycle>,
) -> Option<(PathBuf, String, bool)> {
    let url_trimmed = icon.url.trim();
    if url_trimmed.is_empty() {
        return None;
    }
    if let Some(cycle) = noncatalog_cycle {
        let cf = cycle.cache_file.trim();
        if !cf.is_empty() && cycle.selected_url.trim() == url_trimmed {
            let p = icons_dir.join(cf);
            if read_valid_image_file(&p).is_some() {
                let fresh = is_icon_file_fresh(&p);
                return Some((p, cf.to_string(), fresh));
            }
        }
    }
    if let Some((p, fname)) = find_cached_icon_by_url(icons_dir, url_trimmed) {
        let fresh = is_icon_file_fresh(&p);
        return Some((p, fname, fresh));
    }
    None
}

pub(super) fn read_level_cache_path(
    icons_dir: &Path,
    icon: &IconRef<'_>,
) -> Option<(PathBuf, String)> {
    for fname in hash_icon_candidate_filenames(icon) {
        let p = icons_dir.join(&fname);
        if is_icon_file_fresh(&p) && read_valid_image_file(&p).is_some() {
            return Some((p, fname));
        }
    }
    None
}

pub(crate) struct SplitCacheProbe {
    candidates: Vec<(String, bool)>,
}

impl SplitCacheProbe {
    /// Read only SQLite metadata; relative names are validated before entering
    /// the filesystem pool. bool indicates missing catalog metadata to heal.
    pub(crate) fn prepare(
        db: &crate::db::Database,
        icon: &IconRef<'_>,
        is_cataloged: bool,
        cycle: Option<&crate::db::AppIconCycle>,
    ) -> Self {
        let url = icon.url.trim();
        let now = crate::now_secs();
        let mut candidates = Vec::new();
        if !is_cataloged {
            if let Some(cycle) =
                cycle.filter(|c| c.selected_url.trim() == url && is_icon_fresh(c.updated_at, now))
            {
                if !cycle.cache_file.is_empty()
                    && Path::new(&cycle.cache_file).components().count() == 1
                    && matches!(
                        Path::new(&cycle.cache_file).components().next(),
                        Some(std::path::Component::Normal(_))
                    )
                {
                    candidates.push((cycle.cache_file.clone(), false));
                }
            }
        }
        for filename in hash_icon_candidate_filenames(icon) {
            if is_cataloged {
                match db.get_icon_cache_record(&filename) {
                    Ok(Some((recorded, at)))
                        if recorded.trim() == url && is_icon_fresh(at, now) =>
                    {
                        candidates.push((filename, false))
                    }
                    Ok(None) => candidates.push((filename, true)),
                    _ => {}
                }
            } else if !candidates.iter().any(|(name, _)| name == &filename) {
                candidates.push((filename, false));
            }
        }
        Self { candidates }
    }

    pub(crate) fn inspect(self, icons_dir: &Path) -> Option<SplitCacheHit> {
        self.candidates
            .into_iter()
            .find_map(|(filename, missing_meta)| {
                let path = icons_dir.join(&filename);
                (is_icon_file_fresh(&path) && read_valid_image_file(&path).is_some()).then_some(
                    SplitCacheHit {
                        path,
                        filename,
                        missing_meta,
                    },
                )
            })
    }
}

pub(crate) struct SplitCacheHit {
    pub path: PathBuf,
    pub filename: String,
    missing_meta: bool,
}

impl SplitCacheHit {
    pub(crate) fn heal_meta(
        &self,
        db: &crate::db::Database,
        url: &str,
        is_cataloged: bool,
        cycle: Option<&crate::db::AppIconCycle>,
    ) -> bool {
        let url = url.trim();
        if is_cataloged {
            if self.missing_meta {
                let _ = db.insert_icon_cache_url_if_absent(&self.filename, url);
            }
            return db
                .get_icon_cache_record(&self.filename)
                .ok()
                .flatten()
                .is_some_and(|(recorded, at)| {
                    recorded.trim() == url && is_icon_fresh(at, crate::now_secs())
                });
        }
        if let Some(cycle) =
            cycle.filter(|c| c.selected_url.trim() == url && c.cache_file != self.filename)
        {
            // CAS by current snapshot; a manual cycle / cache update during disk IO wins.
            let _ = db.with_immediate_transaction(|| {
                if db.get_icon_cycle(&cycle.app_id)?.as_ref() == Some(cycle) {
                    db.cache_current_icon_selection(
                        &cycle.app_id,
                        cycle.level,
                        url,
                        &self.filename,
                        false,
                    )?;
                }
                Ok(())
            });
        }
        true
    }
}

#[cfg(test)]
pub(crate) fn load_split_cached_path(
    icons_dir: &Path,
    db: &crate::db::Database,
    icon: &IconRef<'_>,
    is_cataloged: bool,
    cycle: Option<&crate::db::AppIconCycle>,
) -> Option<PathBuf> {
    let hit = SplitCacheProbe::prepare(db, icon, is_cataloged, cycle).inspect(icons_dir)?;
    hit.heal_meta(db, icon.url, is_cataloged, cycle)
        .then_some(hit.path)
}

fn cleanup_stale_cycle_variants(icons_dir: &std::path::Path, keep_filename: &str) {
    if let Some(dot) = keep_filename.rfind('.') {
        let keep_stem = &keep_filename[..dot];
        for ext in KNOWN_ICON_EXTS {
            let alt = format!("{}.{}", keep_stem, ext);
            if alt != keep_filename {
                let p = icons_dir.join(&alt);
                if p.is_file() {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
}

/// 图标落盘后待同步到 `icon_cache_meta` 的变更（仅收录图标产生）。
#[derive(Debug, Default)]
pub(crate) struct IconMetaSync {
    /// 同 hash 其它后缀的旧键：删除。
    stale_keys: Vec<String>,
    /// `(最终文件名, 远端地址)`：写入。
    save: Option<(String, String)>,
}

/// 图标落盘阶段产物：最终文件名 + 待同步元数据。
#[derive(Debug)]
pub(crate) struct IconWrite {
    pub(crate) filename: String,
    meta: IconMetaSync,
}

/// 原子写盘：先写入同目录进程内唯一 `.part` 临时文件再 rename 替换目标文件，避免半写/并发碰撞。
fn write_file_atomic(dir: &std::path::Path, filename: &str, bytes: &[u8]) -> std::io::Result<()> {
    static ICON_PART_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nonce = ICON_PART_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = dir.join(format!(
        "{}.{}-{}.part",
        filename,
        std::process::id(),
        nonce
    ));
    let final_path = dir.join(filename);
    std::fs::write(&tmp_path, bytes)?;
    if let Err(e) = std::fs::rename(&tmp_path, &final_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

/// 收录图标落盘：先原子写最终文件，写入成功后才清理同 hash 其它后缀的旧文件。
fn persist_catalog_icon_file(
    icons_dir: &std::path::Path,
    icon: &IconRef<'_>,
    real_ext: &str,
    bytes: &[u8],
) -> Option<IconWrite> {
    let url_trimmed = icon.url.trim();
    if url_trimmed.is_empty() {
        return None;
    }
    let final_filename = hash_icon_filename(url_trimmed, real_ext);
    if final_filename.is_empty() {
        return None;
    }
    write_file_atomic(icons_dir, &final_filename, bytes).ok()?;

    let full = crate::sha256_digest_hex(url_trimmed.as_bytes());
    let hash_stem = &full[..16.min(full.len())];
    let initial_filename = format!("{}.{}", hash_stem, icon.ext);
    let mut stale_keys = Vec::new();
    if initial_filename != final_filename {
        let p = icons_dir.join(&initial_filename);
        if p.is_file() {
            let _ = std::fs::remove_file(&p);
        }
        stale_keys.push(initial_filename.clone());
    }
    for ext in KNOWN_ICON_EXTS {
        let alt = format!("{}.{}", hash_stem, ext);
        if alt != final_filename && alt != initial_filename {
            let p = icons_dir.join(&alt);
            if p.is_file() {
                let _ = std::fs::remove_file(&p);
            }
            stale_keys.push(alt);
        }
    }
    Some(IconWrite {
        filename: final_filename.clone(),
        meta: IconMetaSync {
            stale_keys,
            save: Some((final_filename, url_trimmed.to_string())),
        },
    })
}

/// 落盘阶段（不触 DB）：写图标文件并清理旧变体。
/// 写入失败返回 `None`，旧文件保持不动。
pub(crate) fn write_icon_files(
    icons_dir: &std::path::Path,
    icon: &IconRef<'_>,
    is_cataloged: bool,
    bytes: &[u8],
) -> Option<IconWrite> {
    let real_ext = mime_to_ext(detect_image_mime(bytes));
    if is_cataloged {
        return persist_catalog_icon_file(icons_dir, icon, real_ext, bytes);
    }
    let fname = hash_icon_filename(icon.url, real_ext);
    if fname.is_empty() {
        return None;
    }
    write_file_atomic(icons_dir, &fname, bytes).ok()?;
    cleanup_stale_cycle_variants(icons_dir, &fname);
    Some(IconWrite {
        filename: fname,
        meta: IconMetaSync::default(),
    })
}

/// 元数据阶段（调用方短锁内）：把落盘结果同步到 `icon_cache_meta`。
pub(crate) fn apply_icon_write_meta(db: &crate::db::Database, write: &IconWrite) {
    for key in &write.meta.stale_keys {
        let _ = db.delete_icon_cache_url(key);
    }
    if let Some((key, url)) = &write.meta.save {
        let _ = db.save_icon_cache_url(key, url);
    }
}

/// 写侧单一写入路径：`icons/` 落盘 + `icon_cache_meta` 同步 + 节流配额 LRU。
/// 写入失败返回空串：不删除旧文件，也不写入指向不存在文件的元数据。
pub(crate) fn write_icon_file(
    icons_dir: &std::path::Path,
    db_opt: Option<&crate::db::Database>,
    icon: &IconRef<'_>,
    is_cataloged: bool,
    bytes: &[u8],
) -> String {
    let Some(write) = write_icon_files(icons_dir, icon, is_cataloged, bytes) else {
        return String::new();
    };
    if let Some(db) = db_opt {
        apply_icon_write_meta(db, &write);
    }
    write.filename
}

/// Debounced quota sweep. Acquire the publication gate before sampling
/// protections; both the scan and eviction run outside the SQLite lock.
pub(super) fn note_icon_write(
    context: &crate::CatalogContext,
    signals: &crate::RuntimeSignals,
    db: &Arc<Mutex<crate::db::Database>>,
    icons_dir: &Path,
    written: usize,
) {
    if !context.icon_quota.record(written as u64) {
        return;
    }
    let Some(guard) = signals.tasks().try_icon_prune() else {
        return;
    };
    let gate = context.icon_publication_gate();
    let db = Arc::downgrade(db);
    let dir = icons_dir.to_path_buf();
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    signals.tasks().spawn_blocking_background(&handle, move || {
        let _guard = guard;
        let Ok(_sweep) = gate.try_write_owned() else {
            return;
        };
        let Some(db) = db.upgrade() else {
            return;
        };
        let Some((limits, protected)) = db.lock().ok().and_then(|db| {
            Some((
                icon_quota_limits(Some(&db)),
                db.protected_icon_cycle_files().ok()?,
            ))
        }) else {
            return;
        };
        let _ = prune_icon_dir_with_inventory(&dir, limits, &protected);
    });
}

/// A blocking icon cache mutation outlives a cancelled network waiter, so its
/// tracker token is carried by the actual closure, not its join future.
pub(super) async fn icon_blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    if let Some(signals) = crate::RuntimeSignals::scoped() {
        let handle = tokio::runtime::Handle::current();
        signals
            .tasks()
            .spawn_blocking_background(&handle, work)?
            .await
            .ok()
            .flatten()
    } else {
        tokio::task::spawn_blocking(work).await.ok()
    }
}

/// 图标配额上限 `(max_files, max_bytes)`：DB 设置优先，无 DB 回退基线常量。
fn icon_quota_limits(db_opt: Option<&crate::db::Database>) -> (u64, u64) {
    match db_opt {
        Some(db) => crate::db::cache::asset_quota_limits(db),
        None => (
            crate::db::cache::ASSET_CACHE_MAX_FILES as u64,
            crate::db::cache::ASSET_CACHE_MAX_BYTES,
        ),
    }
}

fn icon_quota_protection(
    db: Option<&crate::db::Database>,
) -> Option<std::collections::HashSet<String>> {
    db.map_or_else(
        || Some(Default::default()),
        |db| db.protected_icon_cycle_files().ok(),
    )
}

/// Apply quota LRU without doing SQLite work in the filesystem pass.
pub fn enforce_icon_quota_lru(db_opt: Option<&crate::db::Database>, icons_dir: &Path) {
    if let Some(protected) = icon_quota_protection(db_opt) {
        let _ = prune_icon_dir_with_inventory(icons_dir, icon_quota_limits(db_opt), &protected);
    }
}

pub fn prune_icon_dir(icons_dir: &Path, limits: (u64, u64)) {
    let _ = prune_icon_dir_with_inventory(icons_dir, limits, &Default::default());
}

/// Return the complete inventory after eviction. An unreadable entry returns
/// an error rather than letting the caller mistake a partial scan for absence.
/// Unknown files, in-progress writes and user-owned icons never enter the
/// eviction list.
pub fn prune_icon_dir_with_inventory(
    icons_dir: &Path,
    (max_files, max_bytes): (u64, u64),
    protected: &std::collections::HashSet<String>,
) -> std::io::Result<std::collections::HashSet<String>> {
    use std::io::{Error, ErrorKind};
    if !std::fs::symlink_metadata(icons_dir)?.is_dir() {
        return Err(Error::from(ErrorKind::NotADirectory));
    }
    prune_icon_entries(
        std::fs::read_dir(icons_dir)?,
        icons_dir,
        (max_files, max_bytes),
        protected,
    )
}

fn prune_icon_entries(
    entries: impl IntoIterator<Item = std::io::Result<std::fs::DirEntry>>,
    icons_dir: &Path,
    (max_files, max_bytes): (u64, u64),
    protected: &std::collections::HashSet<String>,
) -> std::io::Result<std::collections::HashSet<String>> {
    use std::time::UNIX_EPOCH;
    let mut present = std::collections::HashSet::new();
    let mut candidates = Vec::new();
    let mut files = 0_u64;
    let mut bytes = 0_u64;
    for entry in entries {
        let entry = entry?;
        let meta = std::fs::symlink_metadata(entry.path())?;
        if !meta.is_file() {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let owned = name.split_once('.').is_some_and(|(stem, ext)| {
            stem.len() == 16
                && stem.bytes().all(|b| b.is_ascii_hexdigit())
                && KNOWN_ICON_EXTS.contains(&ext)
        });
        if owned {
            files = files.saturating_add(1);
            bytes = bytes.saturating_add(meta.len());
            if !protected.contains(&name) {
                candidates.push((
                    meta.modified().unwrap_or(UNIX_EPOCH),
                    name.clone(),
                    meta.len(),
                ));
            }
        }
        present.insert(name);
    }
    candidates.sort_unstable();
    for (mtime, name, len) in candidates {
        if files <= max_files && bytes <= max_bytes {
            break;
        }
        let path = icons_dir.join(&name);
        // A browser/worker may refresh a cache file while the scan is open.
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| {
            meta.is_file() && meta.len() == len && meta.modified().ok() == Some(mtime)
        }) && std::fs::remove_file(&path).is_ok()
        {
            present.remove(&name);
            files = files.saturating_sub(1);
            bytes = bytes.saturating_sub(len);
        }
    }
    Ok(present)
}

/// 非收录 cycle 行加载或新建唯一落点（按 `canonical_lookup_id` 归一主键）。
pub(crate) fn load_or_new_cycle(
    db: &crate::db::Database,
    lookup_id: &str,
) -> crate::db::AppIconCycle {
    let canon_id = crate::forge::canonical_lookup_id(lookup_id);
    let eff_id = if canon_id.is_empty() {
        lookup_id.trim()
    } else {
        canon_id.as_str()
    };
    db.get_icon_cycle(eff_id).ok().flatten().unwrap_or_else(|| {
        let (owner, repo) = owner_repo_for_new_cycle(lookup_id);
        crate::db::AppIconCycle::new(eff_id, owner, repo)
    })
}

/// 远端图标响应体上限：5 MiB（有界流式读取，超限中断）。
const MAX_ICON_BYTES: usize = 5 * 1024 * 1024;

/// 图标字节拉取与魔数校验唯一落点（token-less 隔离客户端）。
pub(crate) async fn download_icon_bytes(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<u8>, String> {
    let url_trimmed = url.trim();
    if url_trimmed.is_empty() {
        return Err("图标链接不能为空".into());
    }

    let signals = crate::RuntimeSignals::scoped();
    let _network = match &signals {
        Some(sig) => Some(
            sig.tasks()
                .icon_network()
                .acquire()
                .await
                .map_err(|err| err.to_string())?,
        ),
        None => None,
    };
    use yezi_net::executor::{send, success_body, HttpError};
    let request = client
        .get(url_trimmed)
        .headers(crate::forge::http::icon_headers());
    let mut content_type = String::from("-");
    let last_err = match send(
        request,
        yezi_net::client_registry::api_request_timeout(),
        MAX_ICON_BYTES,
        |resp| {
            if let Some(ctype) = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                content_type = ctype.to_string();
            }
            success_body(resp)
        },
    )
    .await
    {
        Ok(resp) if !resp.status().is_success() => format!("HTTP 状态码: {}", resp.status()),
        Ok(resp) if resp.body.is_empty() => format!("响应内容为空(content-type={content_type})"),
        Ok(resp) if is_valid_image(&resp.body) => return Ok(resp.body),
        Ok(_) => format!("响应内容不是有效图片格式(content-type={content_type})"),
        Err(HttpError::TooLarge) => format!("响应内容超过 5 MiB 上限(content-type={content_type})"),
        Err(e) => format!("请求失败: {e}"),
    };

    Err(format!("拉取远程图标失败 ({}): {}", url_trimmed, last_err))
}

pub(super) fn new_configured_icon_client() -> reqwest::Client {
    crate::forge::http::icon_client()
}

pub(super) fn new_configured_api_client() -> reqwest::Client {
    crate::forge::http::api_client()
}

pub(super) async fn ensure_icons_dir_async(icons_dir: &Path) -> PathBuf {
    let path = icons_dir.to_path_buf();
    let fallback = path.clone();
    tokio::task::spawn_blocking(move || ensure_icons_dir(&path))
        .await
        .unwrap_or(fallback)
}

pub(super) fn ensure_icons_dir(icons_dir: &std::path::Path) -> std::path::PathBuf {
    if !icons_dir.exists() {
        let _ = std::fs::create_dir_all(icons_dir);
    }
    icons_dir.to_path_buf()
}

/// 图标单飞落盘产物：最终文件名。
#[derive(Clone)]
pub(super) struct CachedIconFlight {
    pub(super) filename: String,
}

struct IconFileFlight;
type IconFileKey = (
    usize,
    PathBuf,
    String,
    bool,
    crate::request_scope::CredentialKey,
);

/// 单飞下载并原子落盘 `url`：同地址并发调用共享一次下载；文件写入在阻塞线程池执行，
/// DB 锁只覆盖 `icon_cache_meta` 同步。返回缓存产物（失败为 `None`）。
pub(super) async fn cache_icon_url_shared_hit(
    context: &crate::CatalogContext,
    db_arc: &Arc<Mutex<crate::db::Database>>,
    client: &reqwest::Client,
    icons_dir: &Path,
    url: &str,
    is_cataloged: bool,
) -> Option<CachedIconFlight> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let signals = crate::RuntimeSignals::scoped();
    let table = context
        .flights
        .get::<IconFileFlight, IconFileKey, Option<CachedIconFlight>>();
    let key = (
        Arc::as_ptr(db_arc) as usize,
        icons_dir.to_path_buf(),
        url.to_owned(),
        is_cataloged,
        crate::request_scope::CredentialKey::current(None),
    );
    let hit = table
        .run(key, || async {
            let bytes = download_icon_bytes(client, url).await.ok()?;
            let written = bytes.len();
            let publish = context.icon_publication().await;
            let ext = infer_ext_from_url(url).unwrap_or("png");
            let mut write = {
                let dir = icons_dir.to_path_buf();
                let owned_url = url.to_string();
                let bytes_first = bytes.clone();
                let publish = Arc::clone(&publish);
                icon_blocking(move || {
                    let _publish = publish;
                    write_icon_files(
                        &dir,
                        &IconRef::new(&owned_url, ext),
                        is_cataloged,
                        &bytes_first,
                    )
                })
                .await
                .flatten()
            };
            if write.is_none() {
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                let dir = icons_dir.to_path_buf();
                let owned_url = url.to_string();
                let publish = Arc::clone(&publish);
                write = icon_blocking(move || {
                    let _publish = publish;
                    write_icon_files(&dir, &IconRef::new(&owned_url, ext), is_cataloged, &bytes)
                })
                .await
                .flatten();
            }
            let Some(write) = write else {
                log::warn!(
                    target: "app",
                    "icon local cache write failed after retry url={}",
                    yezi_net::log_support::sanitize_url(url)
                );
                return None;
            };
            if let Ok(db) = db_arc.lock() {
                apply_icon_write_meta(&db, &write);
            }
            drop(publish);
            if let Some(signals) = &signals {
                note_icon_write(context, signals, db_arc, icons_dir, written);
            }
            Some(CachedIconFlight {
                filename: write.filename,
            })
        })
        .await
        .as_ref()
        .clone()?;
    if is_cataloged {
        if let Ok(db) = db_arc.lock() {
            let _ = db.save_icon_cache_url(&hit.filename, url);
        }
    }
    Some(hit)
}

/// 单飞下载并落盘 `url`：返回落盘文件名（失败为 `None`）。
pub(crate) async fn cache_icon_url_shared(
    context: &crate::CatalogContext,
    db_arc: &Arc<Mutex<crate::db::Database>>,
    client: &reqwest::Client,
    icons_dir: &std::path::Path,
    url: &str,
    is_cataloged: bool,
) -> Option<String> {
    cache_icon_url_shared_hit(context, db_arc, client, icons_dir, url, is_cataloged)
        .await
        .map(|h| h.filename)
}

/// 后台异步拉取选中图标并补齐磁盘 `icons/` 与 `cache_file`（详情落盘后自愈用）。
/// 同一 `selected_url` 的并发请求只下载一次，各自回写自身 cycle 的 `cache_file`。
pub(crate) fn spawn_cache_selected_icon(
    host: &dyn crate::CatalogHost,
    app_id: String,
    level: i32,
    selected_url: String,
    is_cataloged: bool,
) {
    let context = host.catalog_ctx().clone();
    let db_arc = host.db_handle().clone();
    let icons_dir = host.icons_dir();
    let signals = host.signals();
    let work = async move {
        let client = new_configured_icon_client();
        let icons_dir = ensure_icons_dir_async(&icons_dir).await;
        let Some(fname) = cache_icon_url_shared(
            &context,
            &db_arc,
            &client,
            &icons_dir,
            &selected_url,
            is_cataloged,
        )
        .await
        else {
            return;
        };
        if let Ok(db) = db_arc.lock() {
            let _ = db.cache_current_icon_selection(
                &app_id,
                level,
                &selected_url,
                &fname,
                is_cataloged,
            );
        }
    };
    let stamp = signals.request_generation();
    let scoped = signals.clone();
    signals.spawn_managed(&tokio::runtime::Handle::current(), async move {
        scoped.scope_request(stamp, work).await;
    });
}

#[cfg(test)]
#[tokio::test]
async fn issue34_selected_and_shared_icon_producers_obey_the_instance_body_gate() {
    use crate::CatalogHost as _;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let root = tempfile::tempdir().unwrap();
    let host = crate::TestCatalogHost::test_with_dir(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
        root.path().to_path_buf(),
    );
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    let body = b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1 1'></svg>";
    for n in 0..12 {
        let url = format!("http://{addr}/fixture-{n}.svg");
        spawn_cache_selected_icon(&host, format!("fixture/app-{n}"), 2, url, false);
    }
    let mut open = Vec::new();
    let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: image/svg+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    for expected in [8, 4] {
        for _ in 0..expected {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(2), server.accept())
                .await
                .unwrap()
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            stream.write_all(reply.as_bytes()).await.unwrap();
            stream.write_all(&body[..1]).await.unwrap();
            open.push(stream);
        }
        assert!(
            tokio::time::timeout(Duration::from_millis(60), server.accept())
                .await
                .is_err()
        );
        for mut stream in open.drain(..) {
            stream.write_all(&body[1..]).await.unwrap();
        }
    }
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let count = host.icons_dir().read_dir().map_or(0, |entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|e| e.path().extension().is_some_and(|ext| ext == "svg"))
                    .count()
            });
            if count == 12 && host.signals().tasks().is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(host.signals().tasks().is_empty());
    println!("YEZI34_ICON real_body_peak=8 distinct_completed=12");
}

#[test]
fn issue37_partial_inventory_never_evicts_a_file_from_the_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let first = "aaaaaaaaaaaaaaaa.svg";
    let departed = "bbbbbbbbbbbbbbbb.svg";
    for filename in [first, departed] {
        std::fs::write(dir.path().join(filename), b"fixture").unwrap();
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    entries.sort_by_key(|entry| entry.file_name());
    std::fs::remove_file(dir.path().join(departed)).unwrap();
    let result = prune_icon_entries(
        entries.into_iter().map(Ok),
        dir.path(),
        (0, 0),
        &Default::default(),
    );
    assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::NotFound);
    assert_eq!(std::fs::read(dir.path().join(first)).unwrap(), b"fixture");
}
