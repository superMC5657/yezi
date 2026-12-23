use crate::events::{CoreEvent, UpdateCheckFinished, UpdateCheckProgress};
use crate::installer::managed::{is_version_newer, should_include_update};
use crate::installer::{engine::ExternalEvidenceReader, rpm_deployment::RpmReleaseProof};
use crate::models::{UpdateItem, UpdateRule, WatchUpdatedPayload, WatchedApp};
use crate::repositories::detail_service::{self, LightweightRelease};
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

/// 轻量获取应用最新 Release（入参 id 归一后交由详情决议模块）。
async fn latest_release(
    state: &AppState,
    sources: DetailSources<'_>,
    app_id: &str,
    force_refresh: bool,
) -> Result<LightweightRelease, String> {
    let clean_id = crate::services::require_app_id(app_id)?;
    detail_service::resolve_latest_release_lightweight(state, sources, &clean_id, force_refresh)
        .await
}

/// 统一获取已安装应用的目标最新版本与更新日志：
/// Node 全局包管理器纳管条目优先查询公开 npm registry，失败静默回退 GitHub Release。
async fn latest_version_for_app(
    state: &AppState,
    sources: DetailSources<'_>,
    app: &crate::models::InstalledApp,
    rule_opt: Option<&UpdateRule>,
    force_refresh: bool,
    reader: ExternalEvidenceReader,
) -> Result<(String, String, Option<bool>), String> {
    if force_refresh
        && crate::scanner::NodePm::from_method(&app.install_method).is_some()
        && crate::installer::node_pm::validate_npm_package_name(&app.asset_name).is_ok()
    {
        match crate::installer::node_pm::fetch_latest_npm_version(&app.asset_name).await {
            Ok(npm_ver) => {
                let changelog = if should_include_update(&app.version, &npm_ver, rule_opt) {
                    latest_release(state, sources, &app.app_id, force_refresh)
                        .await
                        .map(|r| r.body)
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                return Ok((npm_ver, changelog, None));
            }
            Err(e) => {
                let mut ev = crate::z_log::WideEvent::new("updater", "npm registry fallback");
                ev.field("id", &app.app_id)
                    .field("reason", crate::log_support::short_reason(&e));
                ev.warn();
            }
        }
    }
    let rel = latest_release(state, sources, &app.app_id, force_refresh).await?;
    if force_refresh && (!rel.remote_confirmed || rel.tag.trim().is_empty()) {
        return Err("本轮未能确认远端版本".into());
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
        .map(|installed_release| should_include_update(installed_release, &rel.tag, rule_opt));
    if same_rpm
        || app.install_method == "deb"
            && state
                .db()?
                .deployed_deb_release(app)
                .map_err(|e| e.to_string())?
                .as_deref()
                == Some(&rel.tag)
    {
        let digests = if force_refresh {
            rel.asset_digests
        } else {
            let raw = app.app_id.split_once('/').and_then(|(o, r)| {
                state
                    .db()
                    .ok()?
                    .get_etag_and_payload(&crate::github::github_latest_release_endpoint(o, r))
                    .ok()
                    .flatten()
            });
            detail_service::release_digests(raw.as_ref().map(|(_, v)| v.as_str()), &rel.tag)
        };
        if let Some(sha) = digests.get(&app.asset_name) {
            changed = Some(!sha.eq_ignore_ascii_case(&app.asset_sha256));
        }
    }
    Ok((rel.tag, rel.body, changed))
}

/// 读取全量更新规则并按 `app_id` 建表；读取失败必须中止，避免已冻结/已隐藏/已跳过应用误报或误发提醒。
fn allowed(tag: &str, rule: Option<&UpdateRule>) -> bool {
    !rule.is_some_and(|r| {
        r.is_frozen
            || r.skipped_version.as_deref().is_some_and(|s| {
                s.trim().trim_start_matches('v') == tag.trim().trim_start_matches('v')
            })
    })
}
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
) -> crate::AppResult<Vec<UpdateItem>> {
    super::installer_query::get_installed_apps(state).await?;
    check_inventory_updates(state, force_refresh).await
}

/// 两端先发布本地盘点，再用同一份已提交视图查远端版本，不重复扫描文件系统。
pub async fn check_inventory_updates(
    state: &AppState,
    force_refresh: bool,
) -> crate::AppResult<Vec<UpdateItem>> {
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
) -> crate::AppResult<Vec<UpdateItem>> {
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
) -> crate::AppResult<Vec<UpdateItem>> {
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

    // 过滤掉已锁定版本的应用；隐藏应用照常检查，以便跳过其新版本
    let eligible_apps: Vec<_> = installed
        .into_iter()
        .filter(|app| {
            !rules_map
                .get(&app.app_id)
                .is_some_and(|rule| rule.is_frozen)
        })
        .collect();

    let total = eligible_apps.len();
    let checked_count = Arc::new(AtomicUsize::new(0));
    let failed_count = Arc::new(AtomicUsize::new(0));
    // 写包时间戳单点：同轮同 `checked_at`，读侧按行比对过期 decisions 一致。
    let checked_at = crate::now_secs();

    hub.emit(CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
        checked: 0,
        total,
        app_id: String::new(),
        app_name: String::new(),
    }));

    // 并发检查并逐项流式推送新版本事件（无序发射），全部完成后发射结束事件。
    let check_stream = stream::iter(eligible_apps)
        .map(|app| {
            let hub = hub.clone();
            let state_ref = state;
            let checked_count = Arc::clone(&checked_count);
            let failed_count = Arc::clone(&failed_count);
            let rule_opt = rules_map.get(&app.app_id).cloned();
            let revision = observed[&app.app_id].1;
            async move {
                let mut found_item: Option<UpdateItem> = None;
                let mut write_row: Option<crate::db::UpdateCheckRow> = None;

                match latest_version_for_app(
                    state_ref,
                    sources,
                    &app,
                    rule_opt.as_ref(),
                    force_refresh,
                    reader,
                )
                .await
                {
                    Ok((latest_version, changelog, build_changed)) => {
                        let has_update = allowed(&latest_version, rule_opt.as_ref())
                            && build_changed.unwrap_or_else(|| {
                                should_include_update(
                                    &app.version,
                                    &latest_version,
                                    rule_opt.as_ref(),
                                )
                            });
                        let (icon, icon_bg) =
                            if let Some(item) = state_ref.catalog.get_catalog_item(&app.app_id) {
                                (Some(item.icon), Some(item.icon_bg))
                            } else {
                                (app.icon.clone(), app.icon_bg.clone())
                            };
                        write_row = Some(crate::db::UpdateCheckRow {
                            build_changed: None,
                            published_at: None,
                            app_id: app.app_id.clone(),
                            app_name: app.app_name.clone(),
                            installed_version: app.version.clone(),
                            latest_version: latest_version.clone(),
                            has_update,
                            changelog: changelog.clone(),
                            icon: icon.clone(),
                            icon_bg: icon_bg.clone(),
                            checked_at,
                        });
                        if has_update {
                            let update_item = UpdateItem {
                                app_id: app.app_id.clone(),
                                app_name: app.app_name.clone(),
                                current_version: app.version.clone(),
                                latest_version,
                                changelog,
                                icon,
                                icon_bg,
                            };
                            // 发现更新立即单项流式推送
                            let current = state_ref.db().ok().and_then(|db| {
                                (db.installation_revision(&app.app_id).ok() == Some(revision))
                                    .then(|| db.get_installed_app(&app.app_id).ok().flatten())
                                    .flatten()
                            });
                            if current.as_ref() == Some(&app) {
                                hub.emit(CoreEvent::UpdateItemFound(update_item.clone()));
                                found_item = Some(update_item);
                            }
                        }
                    }
                    Err(e) => {
                        failed_count.fetch_add(1, Ordering::SeqCst);
                        let mut ev = crate::z_log::WideEvent::new("updater", "item failed");
                        ev.field("id", &app.app_id)
                            .field("host", "github.com")
                            .field("reason", crate::log_support::short_reason(&e));
                        ev.warn();
                    }
                }

                let curr_checked = checked_count.fetch_add(1, Ordering::SeqCst) + 1;
                hub.emit(CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
                    checked: curr_checked,
                    total,
                    app_id: app.app_id,
                    app_name: app.app_name,
                }));

                (found_item, write_row)
            }
        })
        .buffer_unordered(6);

    let results: Vec<(Option<UpdateItem>, Option<crate::db::UpdateCheckRow>)> =
        check_stream.collect().await;
    let mut updates: Vec<UpdateItem> = Vec::new();
    let mut write_rows: Vec<crate::db::UpdateCheckRow> = Vec::new();
    for (item, row) in results {
        if let Some(u) = item {
            updates.push(u);
        }
        if let Some(r) = row {
            write_rows.push(r);
        }
    }

    // 网络等待期间可能已卸载或重新安装；提交与复核共用同一短锁。
    let committed = state.db().map_err(crate::AppError::from).and_then(|db| {
        reconcile_update_results(&db, &observed, &mut updates, &mut write_rows, is_force)
    });

    hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
        total_checked: total,
        total_found: if committed.is_ok() { updates.len() } else { 0 },
    }));
    committed?;

    let mut ev = crate::z_log::WideEvent::new("updater", "check done").with_started(check_start);
    ev.field("total", total)
        .field("updates", updates.len())
        .field("failures", failed_count.load(Ordering::SeqCst))
        .dev("persisted", if is_force { write_rows.len() } else { 0 });
    ev.info();

    if is_force && total > 0 && failed_count.load(Ordering::SeqCst) == total {
        return Err("未能取得任何远端版本，已保留本地更新记录".into());
    }
    Ok(updates)
}

fn reconcile_update_results(
    db: &crate::db::Database,
    observed: &HashMap<String, (crate::models::InstalledApp, i64)>,
    updates: &mut Vec<UpdateItem>,
    rows: &mut Vec<crate::db::UpdateCheckRow>,
    persist: bool,
) -> crate::AppResult<()> {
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
    let rules: HashMap<_, _> = db
        .get_all_rules()?
        .into_iter()
        .map(|r| (r.app_id.clone(), r))
        .collect();
    updates.retain(|item| {
        unchanged.contains(&item.app_id) && allowed(&item.latest_version, rules.get(&item.app_id))
    });
    if persist {
        rows.retain(|row| unchanged.contains(&row.app_id));
        for row in rows.iter_mut() {
            row.has_update &= allowed(&row.latest_version, rules.get(&row.app_id));
        }
        db.save_update_checks_batch(rows)?;
        // 外部卸载仅从本地视图隐藏；恢复后仍应能离线使用原快照。
        let managed: Vec<_> = db
            .get_managed_records()?
            .into_iter()
            .map(|app| app.app_id)
            .collect();
        db.prune_update_results_not_in(&managed)?;
    }
    Ok(())
}

/// 检查关注应用的新版本并推送更新提醒（独立于已安装列表，返回待处理提醒）。
/// 缺省或 `forceRefresh=true` 走 ETag 条件请求联网；`forceRefresh=false` 只读本地缓存。
pub async fn check_watched_updates(
    state: &AppState,
    force_refresh: bool,
) -> crate::AppResult<Vec<WatchUpdatedPayload>> {
    state
        .scope(check_watched_updates_inner(state, force_refresh))
        .await
}

async fn check_watched_updates_inner(
    state: &AppState,
    force_refresh: bool,
) -> crate::AppResult<Vec<WatchUpdatedPayload>> {
    let check_start = std::time::Instant::now();
    let rules_map = load_rules_map(state)?;
    let watch = notify_watched_updates(state, &rules_map, force_refresh).await;

    let mut ev =
        crate::z_log::WideEvent::new("updater", "watch check done").with_started(check_start);
    ev.field("notified", watch.notified)
        .field("deferred", watch.deferred())
        .dev("deferred_err", watch.deferred_err)
        .dev("deferred_baseline", watch.deferred_baseline)
        .dev("deferred_throttle", watch.deferred_throttle);
    ev.info();

    Ok(state.db()?.get_pending_watch_notifications()?)
}

/// 读取本地缓存的待更新列表（纯 DB 只读，校验当前已安装版本与冻结/跳过规则）。
pub fn get_cached_updates(state: &AppState) -> crate::AppResult<Vec<UpdateItem>> {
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
    rows: Vec<UpdateItem>,
) -> Vec<UpdateItem> {
    let installed_map: HashMap<_, _> = installed
        .into_iter()
        .map(|a| (a.app_id, (a.version, a.install_method)))
        .collect();
    let rules_map: HashMap<&str, &UpdateRule> =
        rules.iter().map(|r| (r.app_id.as_str(), r)).collect();
    let mut out: Vec<UpdateItem> = Vec::with_capacity(rows.len());
    for mut item in rows {
        // 已卸载/幽灵不行。
        let Some((current, method)) = installed_map.get(&item.app_id) else {
            continue;
        };
        // 安装版本变更即过期（安装/导入失效缺口的读侧兜底）。
        if current.trim() != item.current_version.trim() {
            continue;
        }
        let rule_opt = rules_map.get(item.app_id.as_str()).copied();
        if !allowed(&item.latest_version, rule_opt)
            || (method != "deb" && !is_version_newer(current, &item.latest_version))
        {
            continue;
        }
        // 当前版本以安装表为准（快照可能滞后一个版本写窗口）。
        item.current_version = current.clone();
        out.push(item);
    }
    out
}

#[derive(Default)]
struct WatchCheckSummary {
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
) -> WatchCheckSummary {
    // 关注列表与提醒频率单次短锁合并读取。
    let (watched, frequency): (Vec<WatchedApp>, String) = match state.db() {
        Ok(db) => (
            db.get_watched_apps().unwrap_or_default(),
            db.get_watch_notify_frequency(),
        ),
        Err(_) => return WatchCheckSummary::default(),
    };
    if watched.is_empty() {
        return WatchCheckSummary::default();
    }
    let now = crate::now_secs();
    let is_daily = frequency.as_str() == "daily";
    let is_force = force_refresh;
    let notified = Arc::new(AtomicUsize::new(0));
    let deferred_err = Arc::new(AtomicUsize::new(0));
    let deferred_baseline = Arc::new(AtomicUsize::new(0));
    let deferred_throttle = Arc::new(AtomicUsize::new(0));

    stream::iter(watched)
        .map(|w| {
            let skip_by_rule = matches!(
                rules_map.get(&w.app_id),
                Some(rule) if rule.is_frozen || rule.is_hidden
            );
            let notified = Arc::clone(&notified);
            let deferred_err = Arc::clone(&deferred_err);
            let deferred_baseline = Arc::clone(&deferred_baseline);
            let deferred_throttle = Arc::clone(&deferred_throttle);
            async move {
                if skip_by_rule {
                    return;
                }
                let rel =
                    match latest_release(state, DetailSources::default(), &w.app_id, force_refresh)
                        .await
                    {
                        Ok(res) => res,
                        Err(_) => {
                            deferred_err.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                    };
                let latest = rel.tag.trim().to_string();
                if latest.is_empty() {
                    return;
                }
                // 上次提醒时间单次读取，供「从未提醒」判定与 daily 节流共用；
                // 读取失败保守跳过本轮（不当作从未提醒、也不绕过节流）。
                let last_notified_at = match state.db().and_then(|db| {
                    db.get_watch_last_notified_at(&w.app_id)
                        .map_err(|e| e.to_string())
                }) {
                    Ok(t) => t,
                    Err(_) => {
                        deferred_err.fetch_add(1, Ordering::Relaxed);
                        return;
                    }
                };
                // 从未提醒过：新关注（无基线），或基线即当前最新版本且从未发出过提醒
                let never_notified_at_latest = match w.last_notified_version.as_deref() {
                    None => true,
                    Some(base) if base.trim() == latest => last_notified_at.is_none(),
                    Some(_) => false,
                };
                if never_notified_at_latest {
                    // 仅尚无基线的新关注计入 deferred_baseline；已有静默基线的应用本轮无事可做，不计数
                    let is_new_watch = w.last_notified_version.is_none();
                    let published_at = rel.published_at.or_else(|| {
                        detail_service::cached_release_published_at(state, &w.app_id, &latest)
                    });
                    match decide_first_seen(published_at, now, is_force) {
                        FirstSeenAction::Notify => {}
                        FirstSeenAction::Baseline => {
                            if is_new_watch {
                                if let Ok(db) = state.db() {
                                    let _ = db.init_watch_baseline(&w.app_id, &latest);
                                }
                                deferred_baseline.fetch_add(1, Ordering::Relaxed);
                            }
                            return;
                        }
                        FirstSeenAction::Defer => {
                            if is_new_watch {
                                deferred_baseline.fetch_add(1, Ordering::Relaxed);
                            }
                            return;
                        }
                    }
                } else {
                    let base = w.last_notified_version.clone().unwrap_or_default();
                    if !is_version_newer(&base, &latest) {
                        return;
                    }
                }
                if is_daily {
                    if let Some(t) = last_notified_at {
                        if now.saturating_sub(t) < DAILY_NOTIFY_INTERVAL_SECONDS {
                            deferred_throttle.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                    }
                }
                if let Ok(db) = state.db() {
                    let _ = db.set_watch_notified(&w.app_id, &latest, now);
                }
                notified.fetch_add(1, Ordering::Relaxed);
                state
                    .events
                    .emit(CoreEvent::WatchUpdated(WatchUpdatedPayload {
                        app_id: w.app_id.clone(),
                        version: latest,
                    }));
            }
        })
        .buffer_unordered(6)
        .for_each(|_| async {})
        .await;

    WatchCheckSummary {
        notified: notified.load(Ordering::Relaxed),
        deferred_err: deferred_err.load(Ordering::Relaxed),
        deferred_baseline: deferred_baseline.load(Ordering::Relaxed),
        deferred_throttle: deferred_throttle.load(Ordering::Relaxed),
    }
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
mod inventory_tests {
    use super::*;

    fn inventory_fixture(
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
            build_changed: None,
            published_at: None,
            app_id: app.app_id.clone(),
            app_name: app.app_name.clone(),
            installed_version: app.version.clone(),
            latest_version: "2.0.0".into(),
            has_update: true,
            changelog: "known".into(),
            icon: None,
            icon_bg: None,
            checked_at: 42,
        };
        rt.state.db().unwrap().save_installed_app(&app).unwrap();
        rt.state.db().unwrap().save_update_check(&row).unwrap();
        (rt, app, row)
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
            let display = latest_release(state, sources, &app.app_id, true)
                .await
                .unwrap();
            assert_eq!(display.tag, fallback);
            assert!(!display.remote_confirmed);
            let err = check_for_updates_inner(state, true, sources)
                .await
                .unwrap_err();
            assert!(err.to_string().contains("未能取得任何远端版本"));
            let retained = rt.updates().get_cached_updates().unwrap();
            assert_eq!(retained.len(), 1);
            assert_eq!(retained[0].latest_version, "2.0.0");
            assert_eq!(retained[0].changelog, "known");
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
        assert_eq!(cached[0].latest_version, "2.0.0");
        let mut late = rt.updates().get_cached_updates().unwrap();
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
        let mut rows = vec![row];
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
        reconcile_update_results(
            &rt.state.db().unwrap(),
            &observed,
            &mut late,
            &mut rows,
            true,
        )
        .unwrap();
        assert!(late.is_empty() && rows.is_empty());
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
            .is_empty());
        assert_eq!(rt.installer().get_installed_apps().await.unwrap().len(), 1);
        assert_eq!(rt.updates().get_cached_updates().unwrap().len(), 1);
    }
}
