use super::settings::{
    is_document, parse_catalog_sources, save_catalog_sources_in_tx, stored_catalog_extras,
};
use crate::db::Database;
use crate::github::{
    catalog_service::{
        has_allowed_license, is_default_catalog_source, prepare_manifest,
        prepare_mirrored_manifest, CatalogSnapshot, CatalogVia, RemoteCatalogFetch,
    },
    CatalogService,
};
use crate::models::{CatalogSourceFailure, CatalogSourceFailureReason, SyncCatalogResult};
use crate::AppState;
use futures_util::StreamExt;
use std::time::Duration;

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogPrimary {
    Official,
    Custom,
    Disabled,
}

fn catalog_primary(config: &crate::config::CatalogConfig) -> CatalogPrimary {
    match primary_source(config) {
        Some(url) if is_default_catalog_source(&url) => CatalogPrimary::Official,
        Some(_) => CatalogPrimary::Custom,
        None => CatalogPrimary::Disabled,
    }
}

#[derive(Debug, serde::Serialize)]
pub struct CatalogSources {
    pub revision: u64,
    pub primary: CatalogPrimary,
    /// A damaged list needs an explicit reset. An empty list is valid.
    pub sources: Option<Vec<String>>,
}

pub type CatalogDocumentReader =
    dyn Fn(String) -> futures_util::future::BoxFuture<'static, Option<Vec<u8>>> + Send + Sync;

impl super::CatalogFacade {
    pub fn catalog_sources(&self) -> crate::AppResult<CatalogSources> {
        let db = self.state.db()?;
        db.with_read_snapshot(|| {
            Ok(CatalogSources {
                revision: source_revision(&db)?,
                primary: catalog_primary(&crate::config::get_project_config().catalog),
                sources: stored_catalog_extras(&db)?,
            })
        })?
    }

    /// The shell can only submit remote URLs or opaque grants from its document picker.
    pub fn save_document_sources(
        &self,
        revision: u64,
        sources: Vec<String>,
        confirmed: bool,
    ) -> crate::AppResult<CatalogSources> {
        let sources = parse_catalog_sources(&serde_json::to_string(&sources)?)
            .map_err(crate::AppError::invalid_input)?;
        if sources
            .iter()
            .any(|s| !is_document(s) && !s.starts_with("https://") && !s.starts_with("http://"))
        {
            return Err(crate::AppError::invalid_input(
                "请通过系统文档选择器添加本地清单",
            ));
        }
        let revision = {
            let db = self.state.db()?;
            let (projection, revision) = db.with_immediate_app_transaction(|| {
                if source_revision(&db)? != revision {
                    return Err("收录清单设置已更改".into());
                }
                match stored_catalog_extras(&db)? {
                    None if !sources.is_empty() => return Err("请先重置损坏的额外源".into()),
                    Some(old) if !confirmed && sources.iter().any(|s| !old.contains(s)) => {
                        return Err("请确认额外源可信".into());
                    }
                    _ => {}
                }
                let projection = save_catalog_sources_in_tx(&self.state.catalog, &db, &sources)?;
                Ok((projection, source_revision(&db)?))
            })?;
            self.state.catalog.publish_projection(projection);
            revision
        };
        self.state
            .events
            .emit(crate::events::CoreEvent::CatalogSynced);
        Ok(CatalogSources {
            revision,
            primary: catalog_primary(&crate::config::get_project_config().catalog),
            sources: Some(sources),
        })
    }

    pub async fn sync_with_documents(
        &self,
        revision: u64,
        force: bool,
        documents_only: bool,
        read: &CatalogDocumentReader,
    ) -> crate::AppResult<SyncCatalogResult> {
        self.sync_documents_from(
            revision,
            force,
            documents_only,
            read,
            &crate::config::get_project_config().catalog,
            crate::github::GITHUB_API_BASE,
        )
        .await
    }

    async fn sync_documents_from(
        &self,
        revision: u64,
        force: bool,
        documents_only: bool,
        read: &CatalogDocumentReader,
        config: &crate::config::CatalogConfig,
        api_base: &str,
    ) -> crate::AppResult<SyncCatalogResult> {
        let result = self
            .state
            .scope(Box::pin(sync_sources(
                &self.state,
                force || documents_only,
                config,
                documents_only,
                Some((revision, read)),
            )))
            .await?;
        let startup = !force && !documents_only;
        if result.updated {
            self.notify_catalog_synced(startup);
        }
        // A committed catalog must reach the UI even if the independent
        // local release lookup outlives the caller's foreground deadline.
        if !documents_only {
            let catalog = self.clone();
            let api_base = api_base.to_owned();
            self.state.signals.spawn_managed(
                &tokio::runtime::Handle::current(),
                Box::pin(async move {
                    if refresh_local_batch(&catalog.state, &api_base).await {
                        catalog.notify_catalog_synced(startup);
                    }
                }),
            );
        }
        Ok(result)
    }

    pub fn notify_catalog_synced(&self, startup: bool) {
        if startup {
            self.state.startup_catalog_synced.mark();
        }
        self.state
            .events
            .emit(crate::events::CoreEvent::CatalogSynced);
    }
}

/// 每日自动同步边界小时（UTC）：06:00 UTC（北京时间 14:00），错开上游每日构建窗口。
pub const CATALOG_SYNC_RESET_UTC_HOUR: u8 = 6;
/// 设置项键：最近一次成功核验/同步远端收录清单的同步日标识（`YYYY-MM-DD`，按北京时间 14:00 / 06:00 UTC 切日）。
pub const SETTING_CATALOG_LAST_SYNCED_DAY: &str = "catalog_last_synced_day";
/// 设置项键：最近一次全部成功同步的清单源有序指纹（切换源后立即允许新源首次同步）。
pub const SETTING_CATALOG_LAST_SYNCED_URL: &str = "catalog_last_synced_url";
const LAST_SYNCED_VERSION: &str = "catalog_last_synced_version";
/// 运行期间检查本地库是否跨过同步日的间隔。同步日未变且没有失败的仓库时不发请求。
pub(crate) const LOCAL_RELEASE_CHECK_PERIOD: std::time::Duration =
    std::time::Duration::from_secs(3600);

fn utc_now() -> time::OffsetDateTime {
    time::OffsetDateTime::now_utc()
}

/// 计算指定时间所属的同步周期日（`YYYY-MM-DD`，以 06:00 UTC / 北京时间下午 14:00 切日）。
pub(crate) fn catalog_sync_cycle_day(now: time::OffsetDateTime) -> String {
    let utc = now.to_offset(time::UtcOffset::UTC);
    let date = if utc.hour() < CATALOG_SYNC_RESET_UTC_HOUR {
        utc.date().previous_day().unwrap_or_else(|| utc.date())
    } else {
        utc.date()
    };
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

/// 判断是否应执行启动后台自动同步：
/// 首次未同步、周期标识无效、清单源变更或已跨过北京时间下午 14:00（06:00 UTC）进入新周期日均放行。
pub(crate) fn should_auto_sync_catalog(
    last_synced_day: Option<&str>,
    last_synced_url: Option<&str>,
    current_url: &str,
    current_cycle_day: &str,
) -> bool {
    if last_synced_url.map(str::trim) != Some(current_url.trim()) {
        return true;
    }
    match last_synced_day.map(str::trim).filter(|s| !s.is_empty()) {
        None => true,
        Some(prev) => prev != current_cycle_day,
    }
}

fn should_skip_daily_auto_sync(
    db: &crate::db::Database,
    url: &str,
    current_cycle_day: &str,
) -> bool {
    // 若目录主表异常为空，不跳过自动同步，确保能尽快恢复远端清单。
    if db.count_catalog_apps().map(|c| c == 0).unwrap_or(true) {
        return false;
    }
    let last_day = db
        .get_setting(SETTING_CATALOG_LAST_SYNCED_DAY)
        .ok()
        .flatten();
    let last_url = db
        .get_setting(SETTING_CATALOG_LAST_SYNCED_URL)
        .ok()
        .flatten();
    !should_auto_sync_catalog(
        last_day.as_deref(),
        last_url.as_deref(),
        url,
        current_cycle_day,
    )
}

fn record_catalog_sync_cycle(
    db: &Database,
    fingerprint: &str,
    cycle_day: &str,
) -> rusqlite::Result<()> {
    db.set_setting(SETTING_CATALOG_LAST_SYNCED_DAY, cycle_day)?;
    db.set_setting(SETTING_CATALOG_LAST_SYNCED_URL, fingerprint)?;
    db.set_setting(LAST_SYNCED_VERSION, env!("CARGO_PKG_VERSION"))
}

/// 收录清单同步：`force=true` 强制拉取远端；否则同周期日内跳过，跨周期走 ETag 条件请求。
pub async fn sync_catalog(state: &AppState, force: bool) -> crate::AppResult<SyncCatalogResult> {
    state
        .scope(async {
            let mut result = run_sync_catalog(state, force).await?;
            result.updated |= sync_local_releases(state, crate::github::GITHUB_API_BASE).await;
            Ok(result)
        })
        .await
}

/// 本地库按仓库独立计日，清单跳过、304 或单源失败都不阻止补齐。
async fn sync_local_releases(state: &AppState, api_base: &str) -> bool {
    let _guard = state.sync_lock.lock().await;
    refresh_local_batch(state, api_base).await
}

// refresh_local_releases checks the catalog revision and credential session
// before committing, so a mobile foreground sync can safely overtake it.
async fn refresh_local_batch(state: &AppState, api_base: &str) -> bool {
    let day = catalog_sync_cycle_day(utc_now());
    crate::github::local_releases::refresh_local_releases(state, &day, api_base)
        .await
        .unwrap_or_else(|_| {
            log::warn!("本地库发布信息刷新失败，沿用缓存");
            false
        })
}

/// 启动后、登录后以及运行中跨过同步日时补齐本地库，随后台任务一起取消。
pub(crate) async fn keep_local_releases_fresh(
    state: &AppState,
    api_base: &str,
    period: std::time::Duration,
    on_change: impl Fn(),
) {
    loop {
        if sync_local_releases(state, api_base).await {
            on_change();
        }
        tokio::select! {
            _ = state.login_notice.notified() => {}
            _ = tokio::time::sleep(period) => {}
        }
    }
}

/// 消费并清零启动后台清单同步待刷新标记（供 UI 订阅就绪后补齐订阅前已完成的更新通知）。
pub fn consume_startup_catalog_synced(state: &AppState) -> bool {
    state
        .startup_catalog_synced
        .pending()
        .is_some_and(|token| state.startup_catalog_synced.acknowledge(token))
}

/// 初次装载、修改来源及网络同步都经过同一套投影，不从已合并的目录推断来源。
const CATALOG_REVISION: &str = "catalog_sources_revision";
const PRIMARY_IDENTITY: &str = "catalog_primary_fingerprint";

fn primary_matches(db: &Database, primary: Option<&str>) -> rusqlite::Result<bool> {
    let expected = sources_fingerprint(primary, &[])?;
    Ok(db
        .get_setting(PRIMARY_IDENTITY)?
        .is_none_or(|active| active == expected))
}

fn bump_revision(db: &Database) -> rusqlite::Result<()> {
    let revision = source_revision(db)?.wrapping_add(1);
    db.set_setting(CATALOG_REVISION, &revision.to_string())?;
    clear_catalog_sync_cycle(db)
}

fn primary_source(config: &crate::config::CatalogConfig) -> Option<String> {
    let value = config.default_source_url.trim();
    if value.is_empty() {
        return None;
    }
    match super::settings::normalized_catalog_source_url(value) {
        Ok(url) => Some(url),
        Err(_) => {
            log::warn!("Invalid [catalog].default_source_url; primary catalog ignored");
            None
        }
    }
}

pub(crate) fn initialize_catalog(
    catalog: &CatalogService,
    db: &Database,
    config: &crate::config::CatalogConfig,
) -> crate::AppResult<()> {
    super::settings::migrate_catalog_sources(db)?;
    let primary = primary_source(config);
    let projection = db.with_immediate_transaction(|| {
        // 只有启动可以切换 TOML 主源。跨进程切换（含关闭和再开启）也会废弃旧请求。
        let identity = sources_fingerprint(primary.as_deref(), &[])?;
        if db.get_setting(PRIMARY_IDENTITY)?.as_deref() != Some(&identity) {
            db.set_setting(PRIMARY_IDENTITY, &identity)?;
            bump_revision(db)?;
        }
        let extras = super::settings::catalog_extras(db)?;
        let fingerprint = sources_fingerprint(primary.as_deref(), &extras)?;
        if db.get_setting(SETTING_CATALOG_LAST_SYNCED_URL)?.as_deref() != Some(fingerprint.as_str())
        {
            clear_catalog_sync_cycle(db)?;
        }
        catalog.reconcile_sources(db, primary.as_deref(), &extras, &[])?;
        catalog.read_projection(db)
    })?;
    catalog.publish_projection(projection);
    Ok(())
}

/// 保存/导入在调用者的事务中立即撤回旧源。递增版本号也能识别同步期间的 A → B → A。
pub(crate) fn reconcile_saved_sources(
    catalog: &CatalogService,
    db: &Database,
    extras: &[String],
) -> rusqlite::Result<()> {
    let primary = primary_source(&crate::config::get_project_config().catalog);
    if !primary_matches(db, primary.as_deref())? {
        return Err(rusqlite::Error::ToSqlConversionFailure(
            "主清单配置已改变，请重启后再保存".into(),
        ));
    }
    bump_revision(db)?;
    catalog.reconcile_sources(db, primary.as_deref(), extras, &[])?;
    Ok(())
}

fn source_revision(db: &Database) -> rusqlite::Result<u64> {
    Ok(db
        .get_setting(CATALOG_REVISION)?
        .and_then(|s| s.parse().ok())
        .unwrap_or(0))
}

fn clear_catalog_sync_cycle(db: &Database) -> rusqlite::Result<()> {
    db.remove_setting(SETTING_CATALOG_LAST_SYNCED_DAY)?;
    db.remove_setting(SETTING_CATALOG_LAST_SYNCED_URL)
}

fn sources_fingerprint(primary: Option<&str>, extras: &[String]) -> rusqlite::Result<String> {
    let bytes = serde_json::to_vec(&(primary, extras))
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    Ok(crate::sha256_digest_hex(&bytes))
}

pub(crate) async fn run_sync_catalog(
    state: &AppState,
    is_force: bool,
) -> crate::AppResult<SyncCatalogResult> {
    sync_with_config(
        state,
        is_force,
        &crate::config::get_project_config().catalog,
    )
    .await
}

async fn fetch_source(
    state: &AppState,
    url: String,
    etag: Option<String>,
    mirror_prefix: &str,
    read: Option<&CatalogDocumentReader>,
) -> Result<Option<CatalogSnapshot>, CatalogSourceFailureReason> {
    let trusted = is_default_catalog_source(&url);
    let mirror_prefix = trusted.then_some(mirror_prefix);
    let fetched = if is_document(&url) {
        let read = read.ok_or(CatalogSourceFailureReason::Address)?;
        let bytes = read(url.clone())
            .await
            .ok_or(CatalogSourceFailureReason::Address)?;
        let tag = etag.clone();
        tokio::task::spawn_blocking(move || {
            RemoteCatalogFetch::from_document(&bytes, tag.as_deref())
        })
        .await
        .map_err(|_| CatalogSourceFailureReason::Manifest)?
    } else {
        state
            .catalog
            .fetch_remote_catalog_with_fallback(&url, etag.as_deref(), mirror_prefix)
            .await
    }
    .map_err(|message| RemoteCatalogFetch::failure_reason(&message))?;
    match fetched.items {
        Some(mut items) => {
            let via = fetched.via;
            if via == CatalogVia::Mirror {
                prepare_mirrored_manifest(&mut items)
                    .map_err(|_| CatalogSourceFailureReason::Manifest)?;
            } else {
                let official = trusted && via == CatalogVia::Direct;
                if !official && items.iter().any(|item| !has_allowed_license(item)) {
                    return Err(CatalogSourceFailureReason::License);
                }
                prepare_manifest(&mut items, official)
                    .map_err(|_| CatalogSourceFailureReason::Manifest)?;
            }
            Ok(Some(CatalogSnapshot {
                url,
                items,
                via,
                etag: fetched.etag,
            }))
        }
        None if etag.is_some() => Ok(None),
        None => Err(CatalogSourceFailureReason::Manifest),
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CatalogSyncKey {
    force: bool,
    documents_only: bool,
    primary: Option<String>,
    extras: Vec<String>,
    revision: u64,
    cycle_day: String,
    mirror: String,
}

struct CatalogSyncFlight;

fn active_sync_mirror(state: &AppState) -> String {
    state
        .mirror
        .lock()
        .ok()
        .and_then(|m| m.active_mirror_prefix())
        .unwrap_or_else(|| crate::mirror::DEFAULT_GH_PROXY.to_string())
}

async fn sync_with_config(
    state: &AppState,
    force: bool,
    config: &crate::config::CatalogConfig,
) -> crate::AppResult<SyncCatalogResult> {
    sync_sources(state, force, config, false, None).await
}

async fn sync_sources(
    state: &AppState,
    force: bool,
    config: &crate::config::CatalogConfig,
    documents_only: bool,
    documents: Option<(u64, &CatalogDocumentReader)>,
) -> crate::AppResult<SyncCatalogResult> {
    // Settings may hold the mirror mutex while saving to SQLite. Never acquire
    // it while holding the DB mutex; the singleflight owns this frozen choice.
    let mirror = active_sync_mirror(state);
    let key = {
        let db = state.db()?;
        // A source edit can overtake a queued mobile refresh before it joins a flight.
        let revision = source_revision(&db)?;
        if documents.is_some_and(|(expected, _)| expected != revision) {
            return Err("收录清单设置已更改，已取消旧同步请求".into());
        }
        CatalogSyncKey {
            force,
            documents_only,
            primary: primary_source(config),
            extras: super::settings::catalog_extras(&db)?,
            revision,
            cycle_day: catalog_sync_cycle_day(utc_now()),
            mirror,
        }
    };
    let flights = state
        .signals
        .request_flights()
        .get::<CatalogSyncFlight, CatalogSyncKey, crate::AppResult<SyncCatalogResult>>();
    let read = documents.map(|(_, read)| read);
    (*flights
        .run(key.clone(), || sync_once(state, key, read))
        .await)
        .clone()
}

async fn sync_once(
    state: &AppState,
    key: CatalogSyncKey,
    read: Option<&CatalogDocumentReader>,
) -> crate::AppResult<SyncCatalogResult> {
    // Include time waiting on another sync in the mobile fetch budget. Leave
    // two seconds of the shell's 15s deadline to commit the projection.
    let deadline = read.map(|_| tokio::time::Instant::now() + Duration::from_secs(13));
    // Different modes are not merged, but continue to serialize authoritative commits.
    let _sync_guard = state.sync_lock.lock().await;
    let start = std::time::Instant::now();
    let CatalogSyncKey {
        force,
        documents_only,
        primary,
        extras: selected_extras,
        revision: selected_revision,
        cycle_day,
        mirror,
    } = key;
    // 同一事务取得来源、版本与各自缓存；任何网络操作都在释放 SQLite 锁之后。
    let (extras, fingerprint, revision, requests) = {
        let db = state.db()?;
        let plan = db.with_immediate_transaction(|| {
            if !primary_matches(&db, primary.as_deref())? {
                return Ok(None);
            }
            let extras = super::settings::catalog_extras(&db)?;
            if extras != selected_extras || source_revision(&db)? != selected_revision {
                return Ok(None);
            }
            let fingerprint = sources_fingerprint(primary.as_deref(), &extras)?;
            let mut requests = Vec::new();
            // 同日升级也要重读完整清单：旧客户端序列化的快照可能丢弃了新字段。
            let mode = crate::github::refresh::Resource::Catalog.mode(
                force
                    || db.get_setting(LAST_SYNCED_VERSION)?.as_deref()
                        != Some(env!("CARGO_PKG_VERSION")),
            );
            if !mode.use_local() || !should_skip_daily_auto_sync(&db, &fingerprint, &cycle_day) {
                let primary_request = primary.as_ref().map(|url| (0, url));
                for (index, url) in primary_request
                    .into_iter()
                    .chain(extras.iter().enumerate().map(|(i, url)| (i + 1, url)))
                {
                    if documents_only && !is_document(url) {
                        continue;
                    }
                    let etag = if !mode.allow_etag() {
                        None
                    } else {
                        state.catalog.conditional_manifest_etag(&db, url)?
                    };
                    requests.push((index, url.clone(), etag));
                }
            }
            Ok(Some((extras, fingerprint, source_revision(&db)?, requests)))
        })?;
        let Some(plan) = plan else {
            let fresh = db.with_immediate_transaction(|| state.catalog.read_projection(&db))?;
            state.catalog.publish_projection(fresh);
            return Err("主清单配置已改变，请重启后再同步".into());
        };
        plan
    };
    if requests.is_empty() {
        let count = state.catalog.get_catalog_count();
        return Ok(SyncCatalogResult {
            updated: false,
            count,
            failed_sources: 0,
            all_failed: false,
            failures: vec![],
            graduated: vec![],
            message: if primary.is_none() && extras.is_empty() {
                "未启用收录清单".to_string()
            } else {
                format!("收录清单今日已同步，共 {count} 个应用")
            },
        });
    }

    // Even a full wave of stalled providers must free its slots.
    const CONCURRENCY: usize = 3;
    let total = requests.len();
    let mirror = mirror.as_str();
    let requests = futures_util::stream::iter(requests.into_iter().enumerate()).map(
        |(position, (index, url, etag))| async move {
            let fetch = fetch_source(state, url, etag, mirror, read);
            let result = if let Some(deadline) = deadline {
                let waves = (total - position).div_ceil(CONCURRENCY) as u32;
                let now = tokio::time::Instant::now();
                let share = deadline.saturating_duration_since(now) / waves;
                tokio::time::timeout_at(now + share, fetch)
                    .await
                    .unwrap_or(Err(CatalogSourceFailureReason::Address))
            } else {
                fetch.await
            };
            (index, result)
        },
    );
    // Completion order must never change source priority or failure numbering.
    let results: Vec<_> = if deadline.is_some() {
        let mut completed = requests
            .buffer_unordered(CONCURRENCY)
            .collect::<Vec<_>>()
            .await;
        completed.sort_unstable_by_key(|(index, _)| *index);
        completed
    } else {
        requests.buffered(CONCURRENCY).collect().await
    };
    let mut updates = Vec::new();
    let mut failures = Vec::new();
    for (index, result) in results {
        match result {
            Ok(Some(snapshot)) => updates.push(snapshot),
            Ok(None) => {}
            Err(reason) => failures.push(CatalogSourceFailure { index, reason }),
        }
    }

    let db = state.db()?;
    let failed_sources = failures.len();
    let mut ev = crate::z_log::WideEvent::new("catalog", "sync").with_started(start);
    ev.field("sources", total)
        .field("failed", failed_sources)
        .dev("force", force);
    let result = db.with_immediate_transaction(|| {
        if source_revision(&db)? != revision
            || !primary_matches(&db, primary.as_deref())?
            || super::settings::catalog_extras(&db)? != extras
        {
            return Ok(None);
        }
        let retry_seed = failed_sources == total
            && primary.as_deref().is_some_and(is_default_catalog_source)
            && should_use_local_fallback(db.is_strict_errors(), db.count_catalog_apps()? > 0);
        let updated = !updates.is_empty() || retry_seed;
        let graduated = if updated {
            state
                .catalog
                .reconcile_sources(&db, primary.as_deref(), &extras, &updates)?
        } else {
            Vec::new()
        };
        if !documents_only {
            if failed_sources == 0 && !updates.iter().any(|u| u.via == CatalogVia::Mirror) {
                record_catalog_sync_cycle(&db, &fingerprint, &cycle_day)?;
            } else {
                clear_catalog_sync_cycle(&db)?;
            }
        }
        let projection = updated
            .then(|| state.catalog.read_projection(&db))
            .transpose()?;
        Ok(Some((graduated, projection, updated)))
    })?;
    let Some((graduated, projection, updated)) = result else {
        let fresh = db.with_immediate_transaction(|| state.catalog.read_projection(&db))?;
        state.catalog.publish_projection(fresh);
        return Err("收录清单设置已更改，已丢弃旧同步结果".into());
    };
    if let Some(projection) = projection {
        state.catalog.publish_projection(projection);
    }
    let count = state.catalog.get_catalog_count();
    ev.field("updated", updated)
        .field("count", count)
        .dev("graduated", graduated.len());
    let all_failed = failed_sources == total;
    let message = if all_failed {
        ev.error();
        format!("全部 {total} 份收录清单同步失败，请检查清单格式、最终地址或网络后重试")
    } else if failed_sources > 0 {
        ev.warn();
        format!("{failed_sources} 份收录清单同步失败，保留可用缓存，当前共 {count} 个应用")
    } else {
        ev.info();
        format!("收录清单已是最新，共 {count} 个应用")
    };
    Ok(SyncCatalogResult {
        updated,
        count,
        failed_sources,
        failures,
        all_failed,
        message: with_graduation_hint(&message, &graduated),
        graduated,
    })
}

/// 严格模式或已有目录行禁止因网络失败改用本地种子。
pub(crate) fn should_use_local_fallback(strict_errors: bool, catalog_has_rows: bool) -> bool {
    !strict_errors && !catalog_has_rows
}

/// 转正提示拼接到同步消息尾部（无转正原样返回）。
fn with_graduation_hint(base: &str, graduated: &[String]) -> String {
    if graduated.is_empty() {
        base.to_string()
    } else {
        format!(
            "{}；{} 款自维护草稿已转正并自动归档（{}）",
            base,
            graduated.len(),
            graduated.join("、")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::should_use_local_fallback;

    #[test]
    fn strict_mode_skips_local_fallback() {
        assert!(!should_use_local_fallback(true, false));
        assert!(!should_use_local_fallback(true, true));
    }

    #[test]
    fn graceful_mode_uses_local_fallback_only_when_catalog_empty() {
        assert!(should_use_local_fallback(false, false));
        assert!(!should_use_local_fallback(false, true));
    }

    #[test]
    fn graduation_hint_appends_only_on_hits() {
        assert_eq!(super::with_graduation_hint("ok", &[]), "ok".to_string());
        assert_eq!(
            super::with_graduation_hint("ok", &["o/r".to_string()]),
            "ok；1 款自维护草稿已转正并自动归档（o/r）".to_string()
        );
    }

    #[test]
    fn catalog_sync_cycle_day_splits_at_14_00_beijing_time() {
        use time::macros::datetime;

        // 北京时间 13:59:59（05:59:59 UTC）仍归属前一日周期
        let before_1400 = datetime!(2026-11-13 13:59:59 +08:00);
        assert_eq!(super::catalog_sync_cycle_day(before_1400), "2026-11-12");

        // 北京时间 14:00:00（06:00:00 UTC）切入当日新周期
        let at_1400 = datetime!(2026-11-13 14:00:00 +08:00);
        assert_eq!(super::catalog_sync_cycle_day(at_1400), "2026-11-13");

        // 北京时间凌晨 01:30（前一日 17:30 UTC）仍归属前一日（2026-11-12）周期
        let night_after_midnight = datetime!(2026-11-13 01:30:00 +08:00);
        assert_eq!(
            super::catalog_sync_cycle_day(night_after_midnight),
            "2026-11-12"
        );

        // 跨年边界：北京时间 2027-01-01 09:00（01:00 UTC < 06:00 UTC）归属 2026-12-31
        let new_year_morning = datetime!(2027-01-01 09:00:00 +08:00);
        assert_eq!(
            super::catalog_sync_cycle_day(new_year_morning),
            "2026-12-31"
        );
    }

    #[test]
    fn daily_cycle_predicate_covers_first_same_cycle_post_reset_and_source_switch() {
        let url = "https://example.com/catalog.json";

        // 首次从未同步 → 放行
        assert!(super::should_auto_sync_catalog(
            None,
            None,
            url,
            "2026-11-12"
        ));
        // 空周期字符串 → 放行
        assert!(super::should_auto_sync_catalog(
            Some(""),
            Some(url),
            url,
            "2026-11-12"
        ));
        // 同源同同步周期（如昨天 15:00 与今天 10:00 同为 2026-11-12）→ 跳过
        assert!(!super::should_auto_sync_catalog(
            Some("2026-11-12"),
            Some(url),
            url,
            "2026-11-12"
        ));
        // 跨过北京时间 14:00 进入新周期（2026-11-13）→ 放行
        assert!(super::should_auto_sync_catalog(
            Some("2026-11-12"),
            Some(url),
            url,
            "2026-11-13"
        ));
        // 切换清单源即使在同一周期内 → 放行
        assert!(super::should_auto_sync_catalog(
            Some("2026-11-12"),
            Some(url),
            "https://mirror.example.com/catalog.json",
            "2026-11-12"
        ));
    }

    #[test]
    fn db_daily_sync_cycle_roundtrip_blocks_same_cycle_allows_next_day_and_empty_db() {
        let db = crate::db::Database::open_in_memory().unwrap();
        let url = "https://example.com/catalog.json";

        // 未播种且未同步 → 不跳过
        assert!(!super::should_skip_daily_auto_sync(&db, url, "2026-11-12"));

        // 即便记录了本周期日，若 catalog_apps 异常为空仍应放行同步兜底
        super::record_catalog_sync_cycle(&db, url, "2026-11-12").unwrap();
        assert!(!super::should_skip_daily_auto_sync(&db, url, "2026-11-12"));

        // 有目录数据时，同周期日跳过，进入下一周期或切源均放行
        let sample = crate::github::CatalogItem {
            release_repo: None,
            name: "r".to_string(),
            description: "desc".to_string(),
            stars: 1,
            is_verified: true,
            ..crate::services::tests::sample_item("o/r")
        };
        db.seed_catalog_apps_if_empty(&[sample]).unwrap();
        assert!(super::should_skip_daily_auto_sync(&db, url, "2026-11-12"));
        assert!(!super::should_skip_daily_auto_sync(&db, url, "2026-11-13"));
        assert!(!super::should_skip_daily_auto_sync(
            &db,
            "https://other.example.com/catalog.json",
            "2026-11-12"
        ));
    }
}

#[cfg(test)]
mod local_release_tests;
#[cfg(test)]
mod multisource_tests;
