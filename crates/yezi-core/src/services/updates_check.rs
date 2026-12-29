use crate::events::{CoreEvent, UpdateCheckFinished, UpdateCheckProgress};
use crate::installer::managed::{
    has_available_update, is_version_newer, should_include_update, update_allowed as allowed,
};
use crate::installer::{engine::ExternalEvidenceReader, rpm_deployment::RpmReleaseProof};
use crate::models::{SharedUpdateItem, UpdateItem, UpdateRule, WatchUpdatedPayload, WatchedApp};
use crate::repositories::detail_service::{
    self, LightweightRelease, UpdateBatch, UpdateKind, UpdateTarget, BATCH_SIZE,
};
use crate::repositories::DetailSources;
use crate::AppState;
use futures_util::stream::{self, StreamExt};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// 按天限频关注通知的最小间隔时间（秒，24 小时）
pub const DAILY_NOTIFY_INTERVAL_SECONDS: i64 = 24 * 60 * 60;

/// 关注时的「近期发布」窗口（秒，7 天）：从未提醒过的关注应用，其最新 Release
/// 发布不足 7 天即作为一条动态提醒一次，而非静默记为基线。
pub const WATCH_RECENT_RELEASE_SECONDS: i64 = 7 * 24 * 60 * 60;

#[derive(Debug, serde::Serialize)]
pub struct CheckReport<T> {
    pub items: Vec<T>,
    pub unconfirmed: usize,
    pub rate_limited: bool,
}

struct VersionCheck {
    release_target: Option<crate::models::SharedReleaseTarget>,
    latest_version: String,
    changelog: String,
    build_changed: Option<bool>,
    published_at: Option<i64>,
}

fn checks_build(method: &str) -> bool {
    matches!(method, "deb" | "rpm")
}

/// npm 版本以 registry 为准。只有发现更新需要日志或 registry 失败时才加入发布查询。
async fn npm_version(app: &crate::models::InstalledApp, force_refresh: bool) -> Option<String> {
    if force_refresh
        && crate::scanner::NodePm::from_method(&app.install_method).is_some()
        && crate::installer::node_pm::validate_npm_package_name(&app.asset_name).is_ok()
    {
        match crate::installer::node_pm::fetch_latest_npm_version(&app.asset_name).await {
            Ok(version) => return Some(version),
            Err(e) => {
                let mut ev = crate::z_log::WideEvent::new("updater", "npm registry fallback");
                ev.field("id", &app.app_id)
                    .field("reason", crate::log_support::short_reason(&e));
                ev.warn();
            }
        }
    }
    None
}

async fn latest_version_for_app(
    state: &AppState,
    app: &crate::models::InstalledApp,
    force_refresh: bool,
    reader: ExternalEvidenceReader,
    release: Option<Result<LightweightRelease, String>>,
    npm: Option<String>,
) -> Result<VersionCheck, String> {
    if let Some(version) = npm {
        let changelog = release
            .and_then(Result::ok)
            .map(|r| r.body)
            .unwrap_or_default();
        return Ok(VersionCheck {
            release_target: None,
            latest_version: version,
            changelog,
            build_changed: None,
            published_at: None,
        });
    }
    let rel = release.ok_or("未查询发布版本")??;
    if force_refresh && (!rel.remote_confirmed || rel.tag.trim().is_empty()) {
        return Err("本轮未能确认远端版本".into());
    }
    if crate::scanner::NodePm::from_method(&app.install_method).is_some() {
        let latest_version = if force_refresh {
            crate::installer::node_pm::confirm_npm_release(&app.asset_name, &rel.tag).await?
        } else {
            // Offline checks can read repository details even without a prior registry check.
            // Only a cached package result can be used as an exact install target.
            state
                .db()?
                .get_cached_update_version(&app.app_id)
                .map_err(|e| e.to_string())?
                .map(|(version, _)| version)
                .filter(|version| crate::installer::node_pm::is_exact_npm_version(version))
                .ok_or("没有已确认的 npm 包版本")?
        };
        return Ok(VersionCheck {
            release_target: None,
            latest_version,
            changelog: rel.body,
            build_changed: None,
            published_at: None,
        });
    }
    let rpm_release = if app.install_method == "rpm" {
        let proof = RpmReleaseProof::load(&*state.db()?, app).map_err(|e| e.to_string())?;
        if let Some(proof) = proof {
            crate::installer::run_blocking(move || proof.confirmed_release(reader))
                .await
                .map_err(|e| e.to_string())?
        } else {
            None
        }
    } else {
        None
    };
    let same_rpm = rpm_release.as_deref() == Some(rel.tag.as_str());
    let mut changed = rpm_release
        .as_deref()
        .map(|installed_release| is_version_newer(installed_release, &rel.tag));
    if same_rpm
        || app.install_method == "deb"
            && state
                .db()?
                .deployed_deb_release(app)
                .map_err(|e| e.to_string())?
                .as_deref()
                == Some(&rel.tag)
    {
        let from_digest = rel
            .asset_digests
            .get(&app.asset_name)
            .map(|sha| !sha.eq_ignore_ascii_case(&app.asset_sha256));
        changed = if rel.missing_asset.as_ref() == Some(&app.asset_name) {
            Some(false)
        } else if let Some(verdict) = from_digest {
            Some(verdict)
        } else {
            state
                .db()?
                .cached_build_change(&app.app_id, &app.version, &rel.tag)
                .map_err(|e| e.to_string())?
                .or(changed)
        };
    }
    Ok(VersionCheck {
        release_target: rel.target,
        latest_version: rel.tag,
        changelog: rel.body,
        build_changed: changed,
        published_at: rel.published_at,
    })
}

/// 两个检查入口共用分批、按仓库匹配响应和有界并发。无需发布日志的 npm 包不触发额外请求。
async fn release_checks<'a, T: Send + 'a>(
    state: &'a AppState,
    sources: DetailSources<'a>,
    batch: &'a mut UpdateBatch,
    items: Vec<T>,
    target: for<'b> fn(&'b T) -> Option<UpdateTarget<'b>>,
) -> crate::AppResult<(
    &'a UpdateBatch,
    impl futures_util::Stream<Item = (T, Option<Result<LightweightRelease, String>>)> + 'a,
)> {
    let targets: Vec<_> = items.iter().filter_map(target).collect();
    let mut replies = batch
        .fetch(state, sources.github_api_base, &targets)
        .await?;
    let batch = &*batch;
    Ok((
        batch,
        stream::iter(items)
            .map(move |item| {
                let requested = target(&item).map(|t| (t.id.to_owned(), replies.remove(t.id)));
                async move {
                    let result = match requested {
                        Some((id, reply)) => Some(batch.resolve(state, sources, &id, reply).await),
                        None => None,
                    };
                    (item, result)
                }
            })
            .buffer_unordered(6),
    ))
}

/// 读取全量更新规则并按 `app_id` 建表；读取失败必须中止，避免已冻结/已隐藏/已跳过应用误报或误发提醒。
fn load_rules_map(state: &AppState) -> crate::AppResult<HashMap<String, UpdateRule>> {
    let db = state.db()?;
    Ok(db
        .get_all_rules()?
        .into_iter()
        .map(|r| (r.app_id.clone(), r))
        .collect())
}

pub async fn check_for_updates(
    state: &std::sync::Arc<AppState>,
    force_refresh: bool,
) -> crate::AppResult<CheckReport<SharedUpdateItem>> {
    super::installer_query::get_installed_apps(state).await?;
    check_inventory_updates(state, force_refresh).await
}

/// 两端先发布本地盘点，再用同一份已提交视图查远端版本，不重复扫描文件系统。
pub async fn check_inventory_updates(
    state: &AppState,
    force_refresh: bool,
) -> crate::AppResult<CheckReport<SharedUpdateItem>> {
    state
        .scope(check_for_updates_inner(
            state,
            force_refresh,
            DetailSources::default(),
        ))
        .await
}

pub(crate) async fn check_for_updates_inner(
    state: &AppState,
    force_refresh: bool,
    sources: DetailSources<'_>,
) -> crate::AppResult<CheckReport<SharedUpdateItem>> {
    check_inventory_with_evidence(
        state,
        force_refresh,
        sources,
        ExternalEvidenceReader::default(),
    )
    .await
}

pub(crate) async fn check_inventory_with_evidence(
    state: &AppState,
    force_refresh: bool,
    sources: DetailSources<'_>,
    reader: ExternalEvidenceReader,
) -> crate::AppResult<CheckReport<SharedUpdateItem>> {
    let hub = state.events.as_ref();
    // 仅显式手动刷新（force_refresh == true）回写 update_results，默认只读。
    let is_force = force_refresh;
    let check_start = std::time::Instant::now();
    let (installed, observed) = {
        let db = state.db()?;
        let installed = db.get_installed_apps()?;
        let mut observed = HashMap::new();
        for a in &installed {
            observed.insert(
                a.app_id.clone(),
                (a.clone(), db.installation_revision(&a.app_id)?),
            );
        }
        (installed, observed)
    };
    let rules_map = load_rules_map(state)?;

    // 过滤掉由自己更新的程序与已锁定版本的应用；隐藏应用照常检查，以便跳过其新版本
    let eligible_apps: Vec<_> = installed
        .into_iter()
        .filter(|app| !app.is_self_managed())
        .filter(|app| {
            !rules_map
                .get(&app.app_id)
                .is_some_and(|rule| rule.is_frozen)
        })
        .collect();

    let mut batch = UpdateBatch::new(state, is_force, UpdateKind::Installed)?;
    let total = eligible_apps.len();
    let checked_count = AtomicUsize::new(0);
    if is_force {
        hub.emit(CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
            checked: 0,
            total,
            app_id: String::new(),
            app_name: String::new(),
        }));
    }

    // 并发检查并逐项流式推送新版本事件（无序发射），全部完成后发射结束事件。
    let mut write_rows = Vec::with_capacity(total);
    let mut failed = std::collections::HashSet::new();
    let mut fetch_error = None;
    let rules = &rules_map;
    let mut chunks = stream::iter(eligible_apps)
        .map(|app| async move {
            let npm = npm_version(&app, is_force).await;
            let needs_release = npm
                .as_ref()
                .is_none_or(|v| should_include_update(&app.version, v, rules.get(&app.app_id)));
            (app, npm, needs_release)
        })
        .buffer_unordered(6)
        .chunks(BATCH_SIZE);
    while let Some(items) = chunks.next().await {
        let (batch, checks) =
            match release_checks(state, sources, &mut batch, items, |(app, _, needed)| {
                needed.then(|| UpdateTarget {
                    id: &app.app_id,
                    asset: checks_build(&app.install_method)
                        .then_some(app.asset_name.as_str())
                        .filter(|name| !name.is_empty()),
                })
            })
            .await
            {
                Ok(checks) => checks,
                Err(e) => {
                    fetch_error = Some(e);
                    break;
                }
            };
        let check_stream = checks
            .map(|((app, npm, _), reply)| {
                let state_ref = state;
                let checked_count = &checked_count;
                let revision = observed[&app.app_id].1;
                async move {
                    let mut result = Ok(None);

                    match latest_version_for_app(state_ref, &app, force_refresh, reader, reply, npm)
                        .await
                    {
                        Ok(VersionCheck {
                            release_target,
                            latest_version,
                            changelog,
                            build_changed,
                            published_at,
                        }) => {
                            let (icon, icon_bg) = if let Some(item) =
                                state_ref.catalog.get_catalog_item(&app.app_id)
                            {
                                (Some(item.icon), Some(item.icon_bg))
                            } else {
                                (app.icon.clone(), app.icon_bg.clone())
                            };
                            let row = crate::db::UpdateCheckRow {
                                item: UpdateItem {
                                    release_target,
                                    app_id: app.app_id.clone(),
                                    app_name: app.app_name.clone(),
                                    current_version: app.version.clone(),
                                    latest_version,
                                    changelog,
                                    icon,
                                    icon_bg,
                                }
                                .into(),
                                build_changed,
                                published_at,
                                has_update: false,
                                checked_at: crate::now_secs(),
                            };
                            // 推送前和最终提交时分别核对当前规则，离线重算只返回快照。
                            if is_force {
                                let publish = state_ref.db().ok().is_some_and(|db| {
                                    let Ok(rule) = db.get_rule(&app.app_id) else {
                                        return false;
                                    };
                                    has_available_update(
                                        &app.version,
                                        &row.item.latest_version,
                                        rule.as_ref(),
                                        build_changed,
                                    ) && batch.check(state_ref, &db).is_ok()
                                        && batch.still_current(&db, &app.app_id).unwrap_or(false)
                                        && db.installation_revision(&app.app_id).ok()
                                            == Some(revision)
                                        && db.get_installed_app(&app.app_id).ok().flatten().as_ref()
                                            == Some(&app)
                                });
                                if publish {
                                    hub.emit(CoreEvent::UpdateItemFound(row.item.clone()));
                                }
                            }
                            result = Ok(Some(row));
                        }
                        Err(_) if batch.withdrawn(&app.app_id) => {}
                        Err(e) => {
                            result = Err(app.app_id.clone());
                            let mut ev = crate::z_log::WideEvent::new("updater", "item failed");
                            ev.field("id", &app.app_id)
                                .field("host", "github.com")
                                .field("reason", crate::log_support::short_reason(&e));
                            ev.warn();
                        }
                    }

                    if is_force {
                        let curr_checked = checked_count.fetch_add(1, Ordering::SeqCst) + 1;
                        hub.emit(CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
                            checked: curr_checked,
                            total,
                            app_id: app.app_id,
                            app_name: app.app_name,
                        }));
                    }

                    result
                }
            })
            .buffer_unordered(6);

        tokio::pin!(check_stream);
        while let Some(result) = check_stream.next().await {
            match result {
                Ok(Some(row)) => write_rows.push(row),
                Ok(None) => {}
                Err(id) => {
                    failed.insert(id);
                }
            }
        }
    }

    // 网络等待期间可能已卸载或重新安装；提交与复核共用同一短锁。
    let committed = state.db().map_err(crate::AppError::from).and_then(|db| {
        if let Some(error) = fetch_error {
            return Err(error);
        }
        batch.check(state, &db)?;
        let commit = || {
            batch.check(state, &db)?;
            for row in &write_rows {
                if !batch.still_current(&db, &row.item.app_id)? {
                    failed.insert(row.item.app_id.clone());
                }
            }
            write_rows.retain(|row| !failed.contains(&row.item.app_id));
            reconcile_update_results(&db, &observed, write_rows, is_force, &mut failed)
        };
        if is_force {
            db.with_immediate_app_transaction(commit)
        } else {
            commit()
        }
    });

    if is_force {
        hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: total,
            total_found: committed.as_ref().map_or(0, |(items, _)| items.len()),
        }));
    }
    let (updates, persisted) = committed?;

    let mut ev = crate::z_log::WideEvent::new("updater", "check done").with_started(check_start);
    ev.field("total", total)
        .field("updates", updates.len())
        .field("failures", failed.len())
        .dev("persisted", persisted);
    ev.info();

    if is_force && total > 0 && failed.len() == total {
        return Err("未能取得任何远端版本，已保留本地更新记录".into());
    }
    Ok(CheckReport {
        items: updates,
        unconfirmed: failed.len(),
        rate_limited: batch.rate_limited(),
    })
}

fn reconcile_update_results(
    db: &crate::db::Database,
    observed: &HashMap<String, (crate::models::InstalledApp, i64)>,
    mut rows: Vec<crate::db::UpdateCheckRow>,
    persist: bool,
    failed: &mut std::collections::HashSet<String>,
) -> crate::AppResult<(Vec<SharedUpdateItem>, usize)> {
    let current = db.get_installed_apps()?;
    let unchanged: std::collections::HashSet<_> = current
        .iter()
        .filter(|app| {
            observed.get(&app.app_id).is_some_and(|(old, rev)| {
                old == *app && db.installation_revision(&app.app_id).ok() == Some(*rev)
            })
        })
        .map(|app| &app.app_id)
        .collect();
    let rules = db.get_all_rules()?;
    let by_id: HashMap<_, _> = rules.iter().map(|r| (r.app_id.as_str(), r)).collect();
    // 已卸载或替换的安装记录不再参与本次检查，旧请求的失败也不计入未确认数。
    failed.retain(|id| unchanged.contains(id));
    rows.retain(|row| unchanged.contains(&row.item.app_id));
    for row in &mut rows {
        row.has_update = has_available_update(
            &row.item.current_version,
            &row.item.latest_version,
            by_id.get(row.item.app_id.as_str()).copied(),
            row.build_changed,
        );
    }
    let persisted = if persist { rows.len() } else { 0 };
    if persist {
        db.save_update_checks_batch(&rows)?;
        // 外部卸载仅从本地视图隐藏；恢复后仍应能离线使用原快照。
        let managed: Vec<_> = db
            .get_managed_records()?
            .into_iter()
            .map(|app| app.app_id)
            .collect();
        db.prune_update_results_not_in(&managed)?;
        if !failed.is_empty() {
            return Ok((
                filter_cached_updates(current, &rules, db.get_cached_updates()?),
                persisted,
            ));
        }
    }
    let mut updates = Vec::new();
    for row in rows.into_iter().filter(|row| row.has_update) {
        let mut item = row.item;
        if !persist {
            let target = db.checked_target(&item.app_id, &item.latest_version)?;
            Arc::make_mut(&mut item).release_target = target;
        }
        updates.push(item);
    }
    Ok((updates, persisted))
}

/// 检查关注应用的新版本并推送更新提醒（独立于已安装列表，返回待处理提醒）。
/// 手动检查按凭据选择 GraphQL 批次或 REST 条件请求，自动检查只读本地版本。
pub async fn check_watched_updates(
    state: &AppState,
    force_refresh: bool,
) -> crate::AppResult<CheckReport<WatchUpdatedPayload>> {
    state
        .scope(check_watched_updates_inner(
            state,
            force_refresh,
            DetailSources::default(),
        ))
        .await
}

async fn check_watched_updates_inner(
    state: &AppState,
    force_refresh: bool,
    sources: DetailSources<'_>,
) -> crate::AppResult<CheckReport<WatchUpdatedPayload>> {
    let check_start = std::time::Instant::now();
    let rules_map = load_rules_map(state)?;
    let mut batch = UpdateBatch::new(state, force_refresh, UpdateKind::Watched)?;
    let watch =
        notify_watched_updates(state, &rules_map, force_refresh, sources, &mut batch).await?;

    let mut ev =
        crate::z_log::WideEvent::new("updater", "watch check done").with_started(check_start);
    ev.field("notified", watch.notified)
        .field("deferred", watch.deferred())
        .dev("deferred_err", watch.deferred_err)
        .dev("deferred_baseline", watch.deferred_baseline)
        .dev("deferred_throttle", watch.deferred_throttle);
    ev.info();

    let db = state.db()?;
    batch.check(state, &db)?;
    if force_refresh && watch.deferred_err > 0 && watch.deferred_err == watch.checked {
        return Err("未能取得任何远端版本，已保留关注提醒".into());
    }
    Ok(CheckReport {
        items: db.get_pending_watch_notifications()?,
        unconfirmed: watch.deferred_err,
        rate_limited: batch.rate_limited(),
    })
}

/// 读取本地缓存的待更新列表（纯 DB 只读，校验当前已安装版本与冻结/跳过规则）。
pub fn get_cached_updates(state: &AppState) -> crate::AppResult<Vec<SharedUpdateItem>> {
    let (installed, rules, rows) = {
        let db = state.db()?;
        let installed = db.get_installed_apps()?;
        // 规则读取 fail-closed（与 `check_for_updates` 同口径）。
        let rules = db.get_all_rules()?;
        let rows = db.get_cached_updates()?;
        (installed, rules, rows)
    };
    Ok(filter_cached_updates(installed, &rules, rows))
}

pub(super) fn filter_cached_updates(
    installed: Vec<crate::models::InstalledApp>,
    rules: &[UpdateRule],
    mut rows: Vec<UpdateItem>,
) -> Vec<SharedUpdateItem> {
    let installed_map: HashMap<_, _> = installed
        .into_iter()
        .filter(|a| !a.is_self_managed())
        .map(|a| (a.app_id, (a.version, a.install_method)))
        .collect();
    let rules_map: HashMap<&str, &UpdateRule> =
        rules.iter().map(|r| (r.app_id.as_str(), r)).collect();
    rows.retain_mut(|item| {
        // 已卸载/幽灵不行。
        let Some((current, method)) = installed_map.get(&item.app_id) else {
            return false;
        };
        // 安装版本变更即过期（安装/导入失效缺口的读侧兜底）。
        if current.trim() != item.current_version.trim() {
            return false;
        }
        if crate::scanner::NodePm::from_method(method).is_some()
            && !crate::installer::node_pm::is_exact_npm_version(&item.latest_version)
        {
            return false;
        }
        let rule_opt = rules_map.get(item.app_id.as_str()).copied();
        if !allowed(&item.latest_version, rule_opt)
            || (!checks_build(method) && !is_version_newer(current, &item.latest_version))
        {
            return false;
        }
        // 当前版本以安装表为准（快照可能滞后一个版本写窗口）。
        item.current_version.clone_from(current);
        true
    });
    rows.into_iter().map(Arc::new).collect()
}

#[derive(Default)]
struct WatchCheckSummary {
    checked: usize,
    notified: usize,
    deferred_err: usize,
    deferred_baseline: usize,
    deferred_throttle: usize,
}

impl WatchCheckSummary {
    fn deferred(&self) -> usize {
        self.deferred_err + self.deferred_baseline + self.deferred_throttle
    }
}

/// 从未提醒过的关注应用面对其最新版本时的处置。
#[derive(Debug, PartialEq, Eq)]
enum FirstSeenAction {
    /// 最新 Release 发布不足 7 天：提醒一次。
    Notify,
    /// 发布已久：静默记为基线，只提醒之后的新版本。
    Baseline,
    /// 发布时间未知且本轮未联网：暂不建立基线，留待手动检查拿到发布时间再判定。
    Defer,
}

fn decide_first_seen(published_at: Option<i64>, now: i64, is_force: bool) -> FirstSeenAction {
    match published_at {
        Some(t) if now.saturating_sub(t) < WATCH_RECENT_RELEASE_SECONDS => FirstSeenAction::Notify,
        Some(_) => FirstSeenAction::Baseline,
        None if is_force => FirstSeenAction::Baseline,
        None => FirstSeenAction::Defer,
    }
}

/// 遍历关注应用并按通知频率推送新版本提醒；首次关注的近期发布（7 天内）提醒一次，否则记为基线。
async fn notify_watched_updates(
    state: &AppState,
    rules_map: &HashMap<String, UpdateRule>,
    force_refresh: bool,
    sources: DetailSources<'_>,
    batch: &mut UpdateBatch,
) -> crate::AppResult<WatchCheckSummary> {
    let (watched, frequency) = {
        let db = state.db()?;
        (db.get_watched_apps()?, db.get_watch_notify_frequency())
    };
    let now = crate::now_secs();
    let is_daily = frequency == "daily";
    let watched: Vec<_> = watched
        .into_iter()
        .filter(|w| {
            !rules_map
                .get(&w.app_id)
                .is_some_and(|rule| rule.is_frozen || rule.is_hidden)
        })
        .collect();
    let mut summary = WatchCheckSummary {
        checked: watched.len(),
        ..Default::default()
    };
    let mut chunks = stream::iter(watched).chunks(BATCH_SIZE);
    while let Some(items) = chunks.next().await {
        let (batch, mut checks) = release_checks(state, sources, batch, items, |w| {
            Some(UpdateTarget {
                id: &w.app_id,
                asset: None,
            })
        })
        .await?;
        while let Some((watch, result)) = checks.next().await {
            let rel = match result {
                Some(Ok(rel))
                    if (!force_refresh || rel.remote_confirmed) && !rel.tag.trim().is_empty() =>
                {
                    rel
                }
                _ if !force_refresh || batch.withdrawn(&watch.app_id) => continue,
                _ => {
                    summary.deferred_err += 1;
                    continue;
                }
            };
            let latest = rel.tag.trim();
            let published_at = rel.published_at.or_else(|| {
                if watch
                    .last_notified_version
                    .as_deref()
                    .is_some_and(|base| base.trim() != latest)
                {
                    return None;
                }
                detail_service::cached_release_published_at(state, &watch.app_id, latest)
            });
            let db = state.db()?;
            batch.check(state, &db)?;
            if !batch.still_current(&db, &watch.app_id)? {
                summary.deferred_err += 1;
                continue;
            }
            if db
                .get_rule(&watch.app_id)?
                .is_some_and(|r| r.is_hidden || r.is_frozen)
            {
                continue;
            }
            let Some(last_notified_at) = db.current_watch_notification_time(&watch)? else {
                continue;
            };
            if !should_notify_watch(
                &watch,
                last_notified_at,
                latest,
                decide_first_seen(published_at, now, force_refresh),
                &db,
                &mut summary,
            )? {
                continue;
            }
            if is_daily
                && last_notified_at
                    .is_some_and(|t| now.saturating_sub(t) < DAILY_NOTIFY_INTERVAL_SECONDS)
            {
                summary.deferred_throttle += 1;
                continue;
            }
            db.set_watch_notified(&watch.app_id, latest, now)?;
            drop(db);
            summary.notified += 1;
            state
                .events
                .emit(CoreEvent::WatchUpdated(WatchUpdatedPayload {
                    app_id: watch.app_id.clone(),
                    version: latest.to_owned(),
                }));
        }
    }
    Ok(summary)
}

fn should_notify_watch(
    watch: &WatchedApp,
    last_notified_at: Option<i64>,
    latest: &str,
    first_seen: FirstSeenAction,
    db: &crate::db::Database,
    summary: &mut WatchCheckSummary,
) -> crate::AppResult<bool> {
    if let Some(base) = watch.last_notified_version.as_deref() {
        if base.trim() != latest || last_notified_at.is_some() {
            return Ok(is_version_newer(base, latest));
        }
    }
    if first_seen == FirstSeenAction::Notify {
        return Ok(true);
    }
    if watch.last_notified_version.is_none() {
        if first_seen == FirstSeenAction::Baseline {
            db.init_watch_baseline(&watch.app_id, latest)?;
        }
        summary.deferred_baseline += 1;
    }
    Ok(false)
}

#[cfg(test)]
mod watch_first_seen_tests {
    use super::{decide_first_seen, FirstSeenAction, WATCH_RECENT_RELEASE_SECONDS};

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn recent_release_notifies_old_release_baselines() {
        let six_hours_ago = NOW - 6 * 3600;
        assert_eq!(
            decide_first_seen(Some(six_hours_ago), NOW, false),
            FirstSeenAction::Notify
        );
        assert_eq!(
            decide_first_seen(Some(six_hours_ago), NOW, true),
            FirstSeenAction::Notify
        );
        let just_over = NOW - WATCH_RECENT_RELEASE_SECONDS;
        assert_eq!(
            decide_first_seen(Some(just_over), NOW, true),
            FirstSeenAction::Baseline
        );
        assert_eq!(
            decide_first_seen(Some(NOW - 30 * 86400), NOW, false),
            FirstSeenAction::Baseline
        );
    }

    #[test]
    fn unknown_publish_time_defers_offline_and_baselines_online() {
        assert_eq!(decide_first_seen(None, NOW, false), FirstSeenAction::Defer);
        assert_eq!(
            decide_first_seen(None, NOW, true),
            FirstSeenAction::Baseline
        );
    }
}

#[cfg(test)]
mod batch_tests;

#[cfg(test)]
pub(super) mod inventory_tests {
    use super::*;

    pub(in crate::services) fn inventory_fixture(
        dir: &std::path::Path,
        install_path: &std::path::Path,
        method: &str,
    ) -> (
        Arc<crate::runtime::CoreRuntime>,
        crate::models::InstalledApp,
        crate::db::UpdateCheckRow,
    ) {
        let mut opts = crate::runtime::BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let rt = crate::runtime::CoreRuntime::bootstrap(opts).unwrap();
        let app = crate::models::InstalledApp {
            app_id: "acme/widget".into(),
            app_name: "Widget".into(),
            version: "1.0.0".into(),
            version_source: Default::default(),
            installed_at: 1,
            install_method: method.into(),
            install_scope: None,
            install_path: install_path.to_string_lossy().into_owned(),
            asset_name: "widget".into(),
            asset_sha256: String::new(),
            uninstall_command: None,
            icon: None,
            icon_bg: None,
        };
        let row = crate::db::UpdateCheckRow {
            item: UpdateItem {
                release_target: None,
                app_id: app.app_id.clone(),
                app_name: app.app_name.clone(),
                current_version: app.version.clone(),
                latest_version: "2.0.0".into(),
                changelog: "known".into(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            build_changed: None,
            published_at: None,
            has_update: true,
            checked_at: 42,
        };
        rt.state.db().unwrap().save_installed_app(&app).unwrap();
        rt.state.db().unwrap().save_update_check(&row).unwrap();
        (rt, app, row)
    }

    #[tokio::test]
    async fn committed_report_takes_ownership_of_the_checked_release() {
        let dir = tempfile::tempdir().unwrap();
        let (rt, app, mut row) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
        let item = Arc::make_mut(&mut row.item);
        item.changelog = "notes".repeat(4096);
        item.release_target = Some(
            serde_json::from_value(serde_json::json!({
                "app_id": app.app_id, "repo": "org/releases", "id": "42", "tag": "2.0.0",
                "candidates": {"widget.zip": "asset-id"}
            }))
            .unwrap(),
        );
        let original = row.item.clone();
        let db = rt.state.db().unwrap();
        let rev = db.installation_revision(&app.app_id).unwrap();
        let observed = HashMap::from([(app.app_id.clone(), (app, rev))]);
        let (updates, persisted) =
            reconcile_update_results(&db, &observed, vec![row], true, &mut Default::default())
                .unwrap();
        assert_eq!(persisted, 1);
        assert!(Arc::ptr_eq(&updates[0], &original));
        let stored = db.get_cached_updates().unwrap();
        assert!(updates[0].release_target.is_some());
        assert_eq!(updates[0].release_target, stored[0].release_target);
    }

    #[tokio::test]
    async fn forced_check_preserves_known_update_when_remote_only_has_local_fallbacks() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("widget.exe");
        std::fs::write(&exe, b"fixture").unwrap();
        let (rt, app, _) = inventory_fixture(dir.path(), &exe, "portable_zip");
        let state = &rt.state;
        let mut item = state.catalog.get_catalog_items().pop().unwrap();
        item.id = "acme/widget".into();
        item.owner = "acme".into();
        item.repo = "widget".into();
        item.default_version = "1.0.0".into();
        state.catalog.update_items(vec![item]);
        // 合法仓库，使用不受支持的协议，令真实 HTTP 适配器返回 Failed 且不出网。
        let sources = DetailSources {
            github_api_base: Some("offline://fixture"),
            forge: None,
        };
        for fallback in ["1.0.0", "1.5.0"] {
            if fallback == "1.5.0" {
                let endpoint = crate::github::github_latest_release_endpoint("acme", "widget");
                state
                    .db()
                    .unwrap()
                    .save_etag(&endpoint, "old", r#"{"tag_name":"1.5.0","assets":[]}"#, 1)
                    .unwrap();
            }
            let display = UpdateBatch::new(state, true, UpdateKind::Installed)
                .unwrap()
                .resolve(state, sources, &app.app_id, None)
                .await
                .unwrap();
            assert_eq!(display.tag, fallback);
            assert!(!display.remote_confirmed);
            let mut events = state.events.subscribe();
            let err = check_for_updates_inner(state, true, sources)
                .await
                .unwrap_err();
            let frames: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
                .filter(|ev| {
                    matches!(
                        ev,
                        CoreEvent::UpdateCheckProgress(_)
                            | CoreEvent::UpdateItemFound(_)
                            | CoreEvent::UpdateCheckFinished(_)
                    )
                })
                .collect();
            assert!(err.to_string().contains("未能取得任何远端版本"));
            let retained = rt.updates().get_cached_updates().unwrap();
            // 检查失败没有新发现。完成汇总仍统计提交后可见的本地更新。
            let [CoreEvent::UpdateCheckProgress(start), CoreEvent::UpdateCheckProgress(progress), CoreEvent::UpdateCheckFinished(done)] =
                frames.as_slice()
            else {
                panic!("unexpected update frames: {frames:?}");
            };
            assert_eq!((start.checked, progress.checked), (0, 1));
            assert_eq!(progress.app_id, app.app_id);
            assert_eq!((done.total_checked, done.total_found), (1, retained.len()));
            assert_eq!(retained.len(), 1);
            assert_eq!(retained[0].latest_version, "2.0.0");
            assert_eq!(retained[0].changelog, "known");
        }
    }

    #[tokio::test]
    async fn lifecycle_guard_stale_npm_batch_skips_without_success_history() {
        let dir = tempfile::tempdir().unwrap();
        // A bare fixture directory cannot resolve to a real global package manager.
        let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "npm");
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"widget","version":"3.0.0"}"#,
        )
        .unwrap();
        let request = crate::installer::InstallRequest {
            app_id: app.app_id.clone(),
            mode: crate::models::InstallMode::Update,
            expected_version: Some("2.0.0".into()),
            ..Default::default()
        };
        let result = rt
            .installer()
            .install_app_attempt(request, None, Some(8))
            .await
            .unwrap_err();
        assert!(
            matches!(result.error, crate::AppError::AlreadyCurrent),
            "{result:?}"
        );
        assert!(rt
            .state
            .db()
            .unwrap()
            .uninstall_history()
            .unwrap()
            .is_empty());
        let inventory = rt.installer().get_installed_apps().await.unwrap();
        assert_eq!(inventory[0].version, "3.0.0");
        assert!(rt.updates().get_cached_updates().unwrap().is_empty());
    }

    #[tokio::test]
    async fn lifecycle_guard_offline_npm_cannot_offer_unconfirmed_tags() {
        let dir = tempfile::tempdir().unwrap();
        let (rt, _, mut row) = inventory_fixture(dir.path(), dir.path(), "npm");
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"name":"widget","version":"1.0.0"}"#,
        )
        .unwrap();
        for tag in ["rust-v2.0.0", "v2.0.0", "2.0"] {
            Arc::make_mut(&mut row.item).latest_version = tag.into();
            rt.state.db().unwrap().save_update_check(&row).unwrap();
            assert!(rt.updates().get_cached_updates().unwrap().is_empty());
            assert!(rt
                .updates()
                .check_for_updates(false)
                .await
                .unwrap()
                .items
                .is_empty());
        }
    }

    #[tokio::test]
    async fn offline_projection_hides_missing_packages_and_rejects_late_results() {
        let dir = tempfile::tempdir().unwrap();
        let (rt, app, row) = inventory_fixture(dir.path(), dir.path(), "npm");
        let path = dir.path().join("package.json");
        let manifest = r#"{"name":"widget","version":"1.0.0"}"#;
        std::fs::write(&path, manifest).unwrap();
        let observed = rt.installer().get_installed_apps().await.unwrap();
        assert_eq!(observed.len(), 1);
        // 有效 npm 包的非强制检查只读本地版本，不进入 registry 查询。
        let cached = rt.updates().check_for_updates(false).await.unwrap();
        assert_eq!(cached.items[0].latest_version, "2.0.0");
        let late = rt.updates().get_cached_updates().unwrap();
        assert_eq!(late.len(), 1);
        std::fs::remove_file(&path).unwrap();
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
        assert!(rt.updates().get_cached_updates().unwrap().is_empty());
        for method in ["npm", "winget"] {
            let mut old = app.clone();
            old.install_method = method.into();
            {
                let db = rt.state.db().unwrap();
                db.save_installed_app(&old).unwrap();
                db.publish_inventory(std::slice::from_ref(&old.app_id), &[]);
                assert!(db.get_managed_record(&old.app_id).unwrap().is_some());
                assert!(db.get_installed_app(&old.app_id).unwrap().is_none());
            }
            let stale_update = crate::installer::InstallRequest {
                app_id: old.app_id.clone(),
                mode: crate::models::InstallMode::Update,
                ..Default::default()
            };
            let err = rt.installer().install_app(stale_update).await.unwrap_err();
            assert!(err.to_string().contains("已不在已安装列表"));
            let err = rt.installer().uninstall_app(&old.app_id).await.unwrap_err();
            assert!(err.to_string().contains("已不在已安装列表"));
            assert!(rt.state.downloads.snapshot().is_empty());
        }
        let mut failed = app.clone();
        failed.app_id = "not a valid id !!!".into();
        failed.install_method = "portable_zip".into();
        {
            let db = rt.state.db().unwrap();
            db.save_installed_app(&app).unwrap();
            db.publish_inventory(std::slice::from_ref(&app.app_id), &[]);
            db.save_installed_app(&failed).unwrap();
        }
        // 无效坐标在网络调用前失败，覆盖全失败结果及有其他可见项时的快照清理。
        let error = rt
            .updates()
            .check_inventory_updates(true)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("未能取得任何远端版本"));
        {
            let db = rt.state.db().unwrap();
            assert_eq!(
                db.get_cached_update_version(&app.app_id)
                    .unwrap()
                    .unwrap()
                    .0,
                "2.0.0"
            );
            db.remove_installed_app(&failed.app_id).unwrap();
        }
        let observed = HashMap::from([(
            app.app_id.clone(),
            (
                observed[0].clone(),
                rt.state
                    .db()
                    .unwrap()
                    .installation_revision(&app.app_id)
                    .unwrap(),
            ),
        )]);
        let (updates, persisted) = reconcile_update_results(
            &rt.state.db().unwrap(),
            &observed,
            vec![row],
            true,
            &mut Default::default(),
        )
        .unwrap();
        assert!(updates.is_empty() && persisted == 0);
        std::fs::write(&path, "{").unwrap();
        assert!(rt
            .installer()
            .get_installed_apps()
            .await
            .unwrap()
            .is_empty());
        std::fs::write(&path, manifest).unwrap();
        // 仅联网阶段不得自行重复扫描；本地快照仍为空，故不产生网络请求。
        assert!(rt
            .updates()
            .check_inventory_updates(true)
            .await
            .unwrap()
            .items
            .is_empty());
        assert_eq!(rt.installer().get_installed_apps().await.unwrap().len(), 1);
        assert_eq!(rt.updates().get_cached_updates().unwrap().len(), 1);
    }
}
