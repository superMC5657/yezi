//! 已纳管应用（`InstalledApp`）生命周期：盘点自愈、启动路径解析，以及安装/导入/卸载/规则变更后
//! `update_results` 判定快照的统一对齐。命令层只做参数校验与结果映射。

use super::InstallerHost;
use crate::AppResult;
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use yezi_db::Database;
use yezi_model::models::{InstalledApp, UpdateRule, VersionSource};

pub use yezi_model::is_version_newer;

/// 判断是否应提示此更新（应用冻结与跳过版本规则；隐藏应用仍保留以便规则管理跳过版本）。
pub fn should_include_update(
    current_version: &str,
    latest_version: &str,
    rule: Option<&UpdateRule>,
) -> bool {
    has_available_update(current_version, latest_version, rule, None)
}

/// 部署证据优先于展示版本，跳过和冻结始终使用当前规则。
pub fn has_available_update(
    current: &str,
    latest: &str,
    rule: Option<&UpdateRule>,
    build_changed: Option<bool>,
) -> bool {
    update_allowed(latest, rule)
        && build_changed.unwrap_or_else(|| is_version_newer(current, latest))
}

pub fn update_allowed(tag: &str, rule: Option<&UpdateRule>) -> bool {
    !rule.is_some_and(|r| {
        r.is_frozen
            || r.skipped_version.as_deref().is_some_and(|s| {
                s.trim().trim_start_matches('v') == tag.trim().trim_start_matches('v')
            })
    })
}

/// 用上次查到的远端版本按给定本地版本与当前规则重算判定行；无判定行或版本未知时删行，等下次检查。
pub(super) fn rebase_cached_update(db: &Database, app_id: &str, version: &str) {
    let latest = db
        .get_cached_update_version(app_id)
        .ok()
        .flatten()
        .map(|(latest, _)| latest);
    match latest {
        Some(latest) if !version.trim().is_empty() => {
            let rule = db.get_rule(app_id).ok().flatten();
            let changed = db
                .cached_build_change(app_id, version, &latest)
                .ok()
                .flatten();
            let has_update = has_available_update(version, &latest, rule.as_ref(), changed);
            let _ = db.rebase_update_result(app_id, version, has_update);
        }
        _ => {
            let _ = db.remove_update_result(app_id);
        }
    }
}

/// 规则变更后按已安装版本对齐判定行（未安装即删行）。
fn realign_update_result(db: &Database, app_id: &str) {
    let installed = db.get_managed_record(app_id).ok().flatten();
    let version = installed.map(|a| a.version).unwrap_or_default();
    rebase_cached_update(db, app_id, &version);
}

/// 记录安装或纳管导入：新版本即当前，旧判定行过期删除（下次检查重建）。
pub fn record_installed(db: &Database, app: &InstalledApp) -> rusqlite::Result<()> {
    db.in_write_scope(|| {
        if db.record_exists("SELECT 1 FROM installation_instances JOIN cli_paths USING(installation_id) WHERE app_id=?1",[&app.app_id])? {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        db.remove_installed_app(&app.app_id)?;
        db.save_installed_app(app)?;
        db.remove_update_result(&app.app_id)?;
        Ok(())
    })
}

pub(super) fn record_upgrade(db: &Database, app: &InstalledApp) -> rusqlite::Result<()> {
    db.in_write_scope(|| {
        db.installation(&app.app_id)?;
        db.save_installed_app(app)?;
        db.remove_update_result(&app.app_id)?;
        Ok(())
    })
}

/// 卸载或取消纳管：删除安装记录，命中时同步删除判定行；返回是否命中。
pub fn remove_managed(db: &Database, app_id: &str) -> rusqlite::Result<bool> {
    let hit = db.remove_installed_app(app_id)?;
    if hit {
        let _ = db.remove_update_result(app_id);
    }
    Ok(hit)
}

/// 自行更新的程序、Node 全局包和静态自动识别的版本不开放手改与探测。
pub(crate) fn is_version_editable(app: &InstalledApp) -> bool {
    if app.is_self_managed() || yezi_scanner::NodePm::from_method(&app.install_method).is_some() {
        return false;
    }
    app.version.trim().is_empty() || app.version_source.is_editable()
}

/// 校验该已装应用是否允许手动设置或探测版本，统一返回对应业务提示。
pub(crate) fn ensure_version_editable(app: &InstalledApp, for_probe: bool) -> Result<(), String> {
    if app.is_self_managed() {
        return Err("自行更新的程序只从链接目标读取版本".into());
    }
    if yezi_scanner::NodePm::from_method(&app.install_method).is_some() {
        return Err(if for_probe {
            "包管理器托管的应用版本取自 package.json，无需探测"
        } else {
            "包管理器托管的应用版本取自 package.json，不支持手动修改"
        }
        .to_string());
    }
    if !is_version_editable(app) {
        return Err(if for_probe {
            "该应用已有版本号，无需探测"
        } else {
            "该应用由系统或安装器自动识别版本，不支持手动修改"
        }
        .to_string());
    }
    Ok(())
}

/// 校验手动输入的版本号（空字符串表示清空回「版本未知」）。
fn validate_manual_version(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 64 {
        return Err("版本号过长（最多 64 个字符）".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("版本号不能包含空白或控制字符".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err("版本号仅支持 ASCII 字母、数字及 . - _ +".to_string());
    }
    if !trimmed.chars().any(|c| c.is_ascii_digit()) {
        return Err("版本号至少需包含一位数字".to_string());
    }
    Ok(trimmed.to_string())
}

/// 手动设置或清空已纳管应用的版本号，并重算更新判定快照。
pub fn set_installed_version(
    db: &Database,
    app_id: &str,
    raw_version: &str,
) -> Result<String, String> {
    let mut app = db
        .get_installed_app(app_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("未找到已安装或管理的应用: {app_id}"))?;

    ensure_version_editable(&app, false)?;

    let cleaned = validate_manual_version(raw_version)?;
    app.version = cleaned.clone();
    app.version_source = VersionSource::Manual;
    db.save_installed_app(&app).map_err(|e| e.to_string())?;
    rebase_cached_update(db, &app.app_id, &cleaned);
    Ok(cleaned)
}

/// 设置跳过版本并对齐判定行。
pub fn set_app_skip_version(
    db: &Database,
    app_id: &str,
    version: Option<&str>,
) -> rusqlite::Result<()> {
    db.set_skip_version(app_id, version)?;
    realign_update_result(db, app_id);
    Ok(())
}

/// 设置冻结状态并对齐判定行。
pub fn set_app_frozen(db: &Database, app_id: &str, is_frozen: bool) -> rusqlite::Result<()> {
    db.set_frozen_status(app_id, is_frozen)?;
    realign_update_result(db, app_id);
    Ok(())
}

/// 设置隐藏状态并对齐判定行。
pub fn set_app_hidden(db: &Database, app_id: &str, is_hidden: bool) -> rusqlite::Result<()> {
    db.set_hidden_status(app_id, is_hidden)?;
    realign_update_result(db, app_id);
    Ok(())
}

/// 启动时探测到真实路径与记录不同则回写（加速下次启动）；仅路径变化，判定行不受影响。
fn backfill_install_path(
    state: &dyn InstallerHost,
    installed: &Option<InstalledApp>,
    revision: i64,
    guard: &super::coordination::InstallLockGuard,
    recorded: &str,
    found: &str,
) {
    let Some(mut updated) = installed.clone() else {
        return;
    };
    if recorded == found {
        return;
    }
    if guard.lock_path(Path::new(found)).is_err() || guard.invalidate().is_err() {
        return;
    }
    if let Ok(db) = state.db() {
        let _ = db.in_write_scope(|| {
            if db.installation_revision(&updated.app_id)? != revision
                || db.get_installed_app(&updated.app_id)?.as_ref() != Some(&updated)
            {
                return Ok(());
            }
            updated.install_path = found.to_string();
            db.save_installed_app(&updated)
        });
    }
}

/// Projection for the existing asset picker, tied to both generations.
pub fn project_observed_package_choice(
    db: &Database,
    id: &str,
    detail: &mut yezi_model::models::AppDetail,
) -> rusqlite::Result<()> {
    let Some(app) = db.get_installed_app(id)? else {
        return Ok(());
    };
    if app.install_method != super::appx_receipt::IMPORTED
        || super::appx_receipt::Binding::load(db, &app).is_none()
    {
        return Ok(());
    }
    let revision = db.installation_revision(id)?;
    let choices: Vec<_> = detail
        .releases
        .iter()
        .map(|asset| {
            if !asset.actions.is_some_and(|a| a.update.can_attempt()) {
                return None;
            }
            super::appx_receipt::chosen_release(&app, revision, detail, asset)
        })
        .collect();
    for (asset, choice) in detail.releases.iter_mut().zip(choices) {
        if let Some(actions) = &mut asset.actions {
            actions.observed_package_choice = choice;
        }
    }
    Ok(())
}

/// 盘点自愈产物：需回写的变更行、版本被更正的应用、幽灵应用与状态不确定的应用。
struct InstalledRefresh {
    #[cfg(any(windows, feature = "deb-fixture"))]
    appx_observations: BTreeMap<String, super::appx_receipt::Binding>,
    #[cfg(target_os = "linux")]
    deb_proofs: BTreeMap<String, String>,
    #[cfg(target_os = "linux")]
    rpm_observations: BTreeMap<String, super::rpm_deployment::InventoryBinding>,
    #[cfg(target_os = "linux")]
    rpm_missing: HashSet<String>,
    updated: Vec<InstalledApp>,
    /// 本地版本被更正的应用：(app_id, 新版本)，其判定行按新版本重算
    corrected_versions: Vec<(String, String)>,
    ghost_app_ids: Vec<String>,
    uncertain: Vec<String>,
}

/// 已安装应用列表（含路径自愈、导入版本更正与幽灵隐藏）：
/// 短锁读库 → 阻塞线程池做注册表枚举与文件系统探测 → 有变更时再取短锁回写。
pub async fn load_installed_apps(state: &dyn InstallerHost) -> AppResult<Vec<InstalledApp>> {
    load_inventory(state, super::engine::ExternalEvidenceReader::default()).await
}

/// Only the embedding Core supplies the package-evidence reader; none of
/// these probes are chosen by the UI, catalog, or a user-supplied path.
#[doc(hidden)]
pub async fn load_inventory_with_external_evidence(
    state: &dyn InstallerHost,
    reader: super::engine::ExternalEvidenceReader,
) -> AppResult<Vec<InstalledApp>> {
    load_inventory(state, reader).await
}

async fn load_inventory(
    state: &dyn InstallerHost,
    reader: super::engine::ExternalEvidenceReader,
) -> AppResult<Vec<InstalledApp>> {
    // A transient lease conflict or a concurrent commit can invalidate a
    // projection. Retry with a new snapshot, never while holding a DB/OS lock.
    // Inconclusive file evidence alone is not a reason to rescan.
    for delay in [2, 8, 20] {
        let (visible, retry) = inventory_attempt(state, reader).await?;
        if !retry {
            return Ok(visible);
        }
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    }
    Ok(inventory_attempt(state, reader).await?.0)
}

async fn inventory_attempt(
    state: &dyn InstallerHost,
    #[cfg_attr(
        not(any(target_os = "linux", windows, feature = "deb-fixture")),
        allow(unused_variables)
    )]
    reader: super::engine::ExternalEvidenceReader,
) -> AppResult<(Vec<InstalledApp>, bool)> {
    let (revision, apps, expected, hidden, pending_external) = {
        let db = state.db()?;
        db.in_write_scope(|| {
            let apps = db.get_managed_records()?;
            let mut expected = BTreeMap::new();
            let mut hidden = HashSet::new();
            for app in &apps {
                let id = &app.app_id;
                expected.insert(id.clone(), db.installation_revision(id)?);
                if db.get_installed_app(id)?.is_none() {
                    hidden.insert(id.clone());
                }
            }
            let pending = super::external_check::pending_inventory_ids(&db)?;
            Ok((db.inventory_revision(), apps, expected, hidden, pending))
        })?
    };
    #[cfg(target_os = "linux")]
    let evidence = {
        let db = state.db()?;
        apps.iter()
            .filter(|a| a.install_method == "deb" || a.install_method == "system_import")
            .filter_map(|a| match receipt(&db, a) {
                Ok(Some(proof)) if super::deb::Identity::parse(&proof).is_ok() => {
                    Some((a.app_id.clone(), Some(proof)))
                }
                Err(_) if a.install_method == "deb" => Some((a.app_id.clone(), None)),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>()
    };
    #[cfg(target_os = "linux")]
    let rpms = {
        let db = state.db()?;
        apps.iter()
            .filter(|row| row.install_method == "rpm")
            .map(|row| {
                (
                    row.app_id.clone(),
                    super::rpm_deployment::InventoryBinding::load(&db, row)
                        .ok()
                        .flatten(),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    #[cfg(any(windows, feature = "deb-fixture"))]
    let packages = {
        let db = state.db()?;
        apps.iter()
            .filter(|a| super::appx_receipt::is_installed(a))
            .map(|a| (a.app_id.clone(), super::appx_receipt::Binding::load(&db, a)))
            .collect::<BTreeMap<_, _>>()
    };
    #[cfg(target_os = "linux")]
    let deb_src = (!evidence.is_empty())
        .then(|| super::deb::inventory::InventorySource::new(state).ok())
        .flatten();
    let locks = state.install_locks().coordinator.clone();
    let (refresh, _guards, skipped) = super::run_blocking(move || {
        let mut snapshots = BTreeMap::new();
        let mut skipped = HashSet::new();
        for app in apps {
            let id = app.app_id.clone();
            if pending_external.contains(&id) {
                continue;
            }
            match inventory_lease(&locks, &app).and_then(|guard| guard.revision()) {
                Ok(stamp) => {
                    snapshots.insert(id, (app, stamp));
                }
                Err(_) => {
                    skipped.insert(id);
                }
            }
        }
        let apps = snapshots.values().map(|(app, _)| app.clone());
        #[cfg(target_os = "linux")]
        let apps =
            apps.filter(|a| !evidence.contains_key(&a.app_id) && !rpms.contains_key(&a.app_id));
        let mut refresh = refresh_installed_apps(apps.collect());
        #[cfg(target_os = "linux")]
        {
            use super::deb::inventory::Observed;
            let inventory = deb_src.as_ref().and_then(|sys| sys.read().ok());
            for (id, proof) in &evidence {
                let Some((app, _)) = snapshots.get(id) else {
                    continue;
                };
                let seen = inventory
                    .as_ref()
                    .zip(proof.as_ref())
                    .map_or(Observed::Uncertain, |(i, r)| i.app(app, r));
                match seen {
                    Observed::Unchanged => {}
                    Observed::Missing => refresh.ghost_app_ids.push(id.clone()),
                    Observed::Uncertain => refresh.uncertain.push(id.clone()),
                    Observed::Changed(row, receipt) => {
                        refresh.updated.push(*row);
                        refresh.deb_proofs.insert(id.clone(), receipt);
                    }
                }
            }
        }
        #[cfg(target_os = "linux")]
        for (id, binding) in &rpms {
            use super::rpm_deployment::InventoryObservation::*;
            let Some((row, _)) = snapshots.get(id) else {
                continue;
            };
            match binding.as_ref().map_or(Uncertain, |b| b.observe(reader)) {
                Present(current, version)
                    if binding.as_ref() != Some(&current) || row.version != version =>
                {
                    refresh.updated.push(current.successor(row, version));
                    refresh.rpm_observations.insert(id.clone(), current);
                }
                Present(..) => {}
                Missing => {
                    refresh.ghost_app_ids.push(id.clone());
                    refresh.rpm_missing.insert(id.clone());
                }
                Uncertain => refresh.uncertain.push(id.clone()),
            }
        }
        #[cfg(any(windows, feature = "deb-fixture"))]
        {
            for (id, binding) in &packages {
                let Some((row, _)) = snapshots.get(id) else {
                    continue;
                };
                if !refresh.uncertain.contains(id) {
                    refresh.uncertain.push(id.clone());
                }
                let Some(binding) = binding else { continue };
                match binding.observe(reader) {
                    Some(None) => {
                        refresh.uncertain.retain(|v| v != id);
                        refresh.ghost_app_ids.push(id.clone());
                    }
                    Some(Some(current)) if binding.is_current(&current) => {
                        refresh.uncertain.retain(|v| v != id);
                    }
                    Some(Some(current)) => {
                        if let Some((new, observed)) = binding.external_successor(row, &current) {
                            refresh.uncertain.retain(|v| v != id);
                            refresh.updated.push(new);
                            refresh.appx_observations.insert(id.clone(), observed);
                        }
                    }
                    None => {}
                }
            }
        }
        let mut guards = Vec::new();
        for (id, (app, stamp)) in snapshots {
            let updated = refresh.updated.iter().find(|a| a.app_id == id);
            if updated.is_none() && !hidden.contains(&id) && !refresh.ghost_app_ids.contains(&id) {
                continue;
            }
            let acquired = inventory_lease(&locks, &app).and_then(|guard| {
                if guard.revision()? != stamp {
                    return Err("盘点期间资源已变更".into());
                }
                #[cfg(target_os = "linux")]
                if refresh.rpm_missing.contains(&id) {
                    use super::rpm_deployment::InventoryObservation::Missing;
                    if !rpms
                        .get(&id)
                        .and_then(Option::as_ref)
                        .is_some_and(|b| b.observe(reader) == Missing)
                    {
                        return Err("RPM 包在盘点期间已改变".into());
                    }
                    if !hidden.contains(&id) {
                        guard.invalidate()?;
                    }
                }
                if let Some(new) = updated {
                    guard.lock_installed(new)?;
                    #[cfg(target_os = "linux")]
                    if let Some(binding) = refresh.rpm_observations.get(&id) {
                        use super::rpm_deployment::InventoryObservation::Present;
                        if binding.observe(reader) != Present(binding.clone(), new.version.clone())
                        {
                            return Err("RPM 包在盘点期间已改变".into());
                        }
                    }
                    #[cfg(any(windows, feature = "deb-fixture"))]
                    if let Some(binding) = refresh.appx_observations.get(&id) {
                        let current = binding.observe(reader).flatten();
                        if !current.is_some_and(|r| {
                            binding.is_current(&r)
                                && r.version.as_deref() == Some(new.version.as_str())
                        }) {
                            return Err("系统应用包的登记在盘点期间已改变".into());
                        }
                    }
                    guard.invalidate()?;
                }
                Ok(guard)
            });
            match acquired {
                Ok(guard) => guards.push(guard),
                Err(_) => {
                    skipped.insert(id);
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            refresh.deb_proofs.retain(|id, _| !skipped.contains(id));
            refresh
                .rpm_observations
                .retain(|id, _| !skipped.contains(id));
            refresh
                .rpm_missing
                .retain(|id| !skipped.contains(id) && !hidden.contains(id));
        }
        refresh.updated.retain(|row| !skipped.contains(&row.app_id));
        refresh
            .corrected_versions
            .retain(|(id, _)| !skipped.contains(id));
        refresh.ghost_app_ids.retain(|id| !skipped.contains(id));
        let retry = !skipped.is_empty();
        refresh.uncertain.extend(skipped);
        refresh.uncertain.extend(pending_external);
        (refresh, guards, retry)
    })
    .await?;
    let (mut visible, published) = {
        let db = state.db()?;
        let published = commit_inventory(&db, revision, &expected, &refresh)?;
        (db.get_installed_apps()?, published)
    };
    drop(_guards);
    fill_installed_icons(state, &mut visible);
    Ok((visible, skipped || !published))
}

fn inventory_lease(
    locks: &super::coordination::Coordinator,
    app: &InstalledApp,
) -> Result<super::coordination::InstallLockGuard, String> {
    let guard = locks.try_acquire(&app.app_id)?;
    guard.lock_installed(app)?;
    Ok(guard)
}

fn commit_inventory(
    db: &Database,
    revision: u64,
    expected: &BTreeMap<String, i64>,
    refresh: &InstalledRefresh,
) -> rusqlite::Result<bool> {
    db.in_write_scope(|| {
        if db.inventory_revision() != revision {
            return Ok(false);
        }
        for (id, rev) in expected {
            if db.installation_revision(id)? != *rev {
                return Ok(false);
            }
        }
        apply_refresh_writes(db, refresh)?;
        db.publish_inventory(&refresh.ghost_app_ids, &refresh.uncertain);
        Ok(true)
    })
}

/// 自愈结果回写：变更行落库，版本被更正的应用按新版本重算判定行。
fn apply_refresh_writes(db: &Database, refresh: &InstalledRefresh) -> rusqlite::Result<()> {
    for updated in &refresh.updated {
        db.save_installed_app(updated)?;
        #[cfg(target_os = "linux")]
        if let Some(binding) = refresh.rpm_observations.get(&updated.app_id) {
            binding.save(db, updated)?;
        }
        #[cfg(any(windows, feature = "deb-fixture"))]
        if let Some(binding) = refresh.appx_observations.get(&updated.app_id) {
            binding.save_observed(db, updated)?;
        }
        #[cfg(target_os = "linux")]
        if let Some(proof) = refresh.deb_proofs.get(&updated.app_id) {
            save_receipt(db, updated, proof)?;
            db.remove_update_result(&updated.app_id)?;
        }
    }
    #[cfg(target_os = "linux")]
    for id in &refresh.rpm_missing {
        db.advance_preview(&db.installation(id)?)?;
        db.remove_update_result(id)?;
    }
    for (app_id, version) in &refresh.corrected_versions {
        rebase_cached_update(db, app_id, version);
    }
    Ok(())
}

/// 图标补全：收录项取目录官方图标，其余取 `app_details` 摘要（单次分片查询，不读 README 等大字段）。
fn fill_installed_icons(state: &dyn InstallerHost, apps: &mut [InstalledApp]) {
    let mut detail_ids: Vec<String> = Vec::new();
    for app in apps.iter_mut().filter(|a| a.icon.is_none()) {
        if let Some(item) = state.get_catalog_item(&app.app_id) {
            app.icon = Some(item.icon);
            app.icon_bg = Some(item.icon_bg);
        } else {
            detail_ids.push(app.app_id.clone());
        }
    }
    if detail_ids.is_empty() {
        return;
    }
    let details = match state.db() {
        Ok(db) => db
            .get_app_detail_summaries_batch(&detail_ids, false)
            .unwrap_or_default(),
        Err(_) => return,
    };
    for app in apps.iter_mut().filter(|a| a.icon.is_none()) {
        let Some(detail) = details.get(app.app_id.trim()) else {
            continue;
        };
        if !detail.core.icon.trim().is_empty() {
            app.icon = Some(detail.core.icon.clone());
        }
        if !detail.core.icon_bg.trim().is_empty() {
            app.icon_bg = Some(detail.core.icon_bg.clone());
        }
    }
}

/// 静态证据只读，不启动应用或包管理器。仅明确不存在时返回 false；
/// 权限、设备、损坏的清单等不确定状态留给调用方保留上次盘点结论。
pub fn installed_path_present(app: &InstalledApp) -> io::Result<bool> {
    let path = Path::new(yezi_scanner::version::unquote_path(&app.install_path));
    if path.as_os_str().is_empty() {
        return Ok(false);
    }
    if app.is_self_managed() {
        return Ok(yezi_scanner::linked::resolve(path).is_some());
    }
    if yezi_scanner::NodePm::from_method(&app.install_method).is_some() {
        return Ok(node_evidence(app)?.is_some());
    }
    super::protected::check_entry_owner(app).map_err(io::Error::other)?;
    program_present(path, &app.app_name, &app.app_id)
}

fn node_evidence(app: &InstalledApp) -> io::Result<Option<super::node_pm::InstalledNodePkgMeta>> {
    let dir = Path::new(&app.install_path);
    if dir.as_os_str().is_empty() || !dir.join("package.json").try_exists()? {
        return Ok(None);
    }
    let meta = super::node_pm::read_package_meta(dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "无法读取包清单"))?;
    Ok((app.asset_name.is_empty() || meta.name == app.asset_name).then_some(meta))
}

pub(super) fn program_present(path: &Path, name: &str, id: &str) -> io::Result<bool> {
    program_entry(path, name, id).map(|entry| entry.is_some())
}

/// 明确声明的程序名是按应用 ID 隔离的例外，不向安装器或更新器开放模糊匹配。
pub(super) fn is_declared_entry(name: &str, id: &str, file_name: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::LazyLock;
    // 盘点在阻塞线程执行，不持有目录服务。只保留离线清单的程序名索引。
    static ENTRIES: LazyLock<HashMap<String, Vec<String>>> = LazyLock::new(|| {
        serde_json::from_str::<Vec<yezi_model::CatalogItem>>(
            yezi_net::config::embedded_catalog_json(),
        )
        .unwrap_or_default()
        .into_iter()
        .map(|app| {
            let mut entries = app.get_identifiers("windows");
            if !cfg!(windows) {
                entries
                    .extend(app.get_identifiers(yezi_model::CatalogItem::current_platform_key()));
            }
            (app.id.to_ascii_lowercase(), entries)
        })
        .collect()
    });
    let repo = id.rsplit('/').next().unwrap_or(id);
    ENTRIES
        .get(&id.to_ascii_lowercase())
        .is_some_and(|entries| {
            entries
                .iter()
                .any(|exe| exe.eq_ignore_ascii_case(file_name))
                && !yezi_scanner::types::is_installer_asset_identifier(file_name, repo, name)
        })
}

pub(super) fn is_program_candidate(name: &str, id: &str, file: &str) -> bool {
    let helper = file.eq_ignore_ascii_case("helper.exe") || file.eq_ignore_ascii_case("helper");
    (!helper && !yezi_scanner::AppScanner::is_auxiliary_executable_name(file))
        || is_declared_entry(name, id, file)
}

pub(super) fn program_entry(path: &Path, name: &str, id: &str) -> io::Result<Option<PathBuf>> {
    program_entry_for(path, name, id, yezi_assets::TargetHost::current().os)
}

/// Only executable entries are eligible for a directory match. On Windows,
/// a same-stem marker without an executable suffix is not a program.
pub(super) fn executable_entry(path: &Path, os: yezi_assets::DetectedOs) -> bool {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return true;
    }
    if os == yezi_assets::DetectedOs::Windows {
        return false;
    }
    #[cfg(unix)]
    {
        yezi_scanner::AppScanner::has_exec_permission(path)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub(super) fn program_entry_for(
    path: &Path,
    name: &str,
    id: &str,
    os: yezi_assets::DetectedOs,
) -> io::Result<Option<PathBuf>> {
    use yezi_scanner::ScanConfig;
    let meta = match path.metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if meta.is_file() {
        // 已记录的精确路径优先；Unix 上权限可暂时被撤回，不能据此认定卸载。
        return Ok(Some(path.to_owned()));
    }
    if !meta.is_dir() {
        return Ok(None);
    }
    let repo = id.rsplit('/').next().unwrap_or(id);
    let configs = [ScanConfig::from(repo), ScanConfig::from(name)];
    // 此处不是全盘发现。通用扫描的“目录仅剩一个 EXE”可能指向用户文件或 helper，
    // 必须有主程序身份、便携清单或应用包入口作证，且不能跟随子目录中的符号链接。
    let bundle = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app"));
    let manifest_exe = super::portable::single_manifest_exe(path, name, id)?;
    let mut dirs = vec![path.to_owned()];
    if bundle {
        dirs = vec![path.join("Contents/MacOS")];
    } else {
        for entry in path.read_dir()? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                let sub = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if sub.starts_with("app-")
                    || sub == "bin"
                    || configs.iter().any(|c| {
                        c.search_subdirs
                            .iter()
                            .any(|s| s.eq_ignore_ascii_case(&sub))
                    })
                {
                    dirs.push(entry.path());
                }
            }
        }
    }
    let mut primary_entry = None;
    let mut bundle_entry = None;
    let mut bundle_ambiguous = false;
    for dir in dirs {
        if !dir.try_exists()? {
            continue;
        }
        for entry in dir.read_dir()? {
            let entry = entry?;
            let filename = entry.file_name();
            let file = filename.to_string_lossy();
            if !is_program_candidate(name, id, &file) {
                continue;
            }
            let target = matches_program_identity(name, id, &file, &configs);
            let tracked = dir == path
                && manifest_exe
                    .as_ref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&file));
            if !(bundle || target || tracked) || !entry.file_type()?.is_file() {
                continue;
            }
            let p = entry.path();
            if p.try_exists()? {
                if !executable_entry(&p, os) {
                    continue;
                }
                if target || tracked {
                    if primary_entry.replace(p).is_some() {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "有多个符合应用身份的主程序，无法唯一确认入口",
                        ));
                    }
                } else {
                    bundle_ambiguous |= bundle_entry.replace(p).is_some();
                }
            }
        }
    }
    Ok(primary_entry.or(bundle_entry.filter(|_| !bundle_ambiguous)))
}

fn matches_program_identity(
    name: &str,
    id: &str,
    file: &str,
    configs: &[yezi_scanner::ScanConfig],
) -> bool {
    let repo = id.rsplit('/').next().unwrap_or(id);
    configs.iter().any(|cfg| {
        cfg.target_executables.iter().any(|t| {
            t.eq_ignore_ascii_case(file) || t.trim_end_matches(".exe").eq_ignore_ascii_case(file)
        })
    }) || file.eq_ignore_ascii_case(repo)
        || file.eq_ignore_ascii_case(name)
        || is_declared_entry(name, id, file)
}

/// 系统发现可能只命中安装目录中的孤立 EXE；与已登记的精确路径不同，
/// 替换入口必须另有原主程序名、应用标识或目录声明作证。
fn replacement_present(app: &InstalledApp, candidate: &Path) -> io::Result<bool> {
    let name = &app.app_name;
    let id = &app.app_id;
    let Some(entry) = program_entry(candidate, name, id)? else {
        return Ok(false);
    };
    let Some(file) = entry.file_name().and_then(|n| n.to_str()) else {
        return Ok(false);
    };
    if !is_program_candidate(name, id, file) {
        return Ok(false);
    }
    let previous = Path::new(yezi_scanner::version::unquote_path(&app.install_path));
    if previous
        .file_name()
        .is_some_and(|old| old.eq_ignore_ascii_case(file))
    {
        return Ok(true);
    }
    let repo = id.rsplit('/').next().unwrap_or(id);
    let configs = [
        yezi_scanner::ScanConfig::from(repo),
        yezi_scanner::ScanConfig::from(name),
    ];
    Ok(matches_program_identity(name, id, file, &configs))
}

/// 路径自愈、导入版本与安装时间更正（零 DB；注册表只在有导入应用时枚举一次）。
fn refresh_installed_apps(apps: Vec<InstalledApp>) -> InstalledRefresh {
    refresh_installed_apps_with(apps, |app| {
        yezi_scanner::AppScanner::resolve_installed_app_path(&app.app_name, &app.app_id, None)
    })
}

fn is_portable(app: &InstalledApp) -> bool {
    app.install_scope == Some(super::InstallScope::YeziPortable)
        || app.install_method.starts_with("portable_")
}

fn refresh_installed_apps_with(
    mut apps: Vec<InstalledApp>,
    resolve: impl Fn(&InstalledApp) -> Option<String>,
) -> InstalledRefresh {
    let mut updated = Vec::new();
    let mut corrected_versions: Vec<(String, String)> = Vec::new();
    let mut ghost_app_ids = Vec::new();
    let mut uncertain = Vec::new();
    let mut registry_entries: Option<Vec<yezi_scanner::ScannedRawApp>> = None;

    for app in &mut apps {
        let mut app_changed = false;

        if yezi_scanner::NodePm::from_method(&app.install_method).is_some() {
            let Ok(evidence) = node_evidence(app) else {
                uncertain.push(app.app_id.clone());
                continue;
            };
            if let Some(meta) = evidence {
                if !meta.version.trim().is_empty()
                    && !yezi_scanner::version::same_version(&meta.version, &app.version)
                {
                    corrected_versions.push((app.app_id.clone(), meta.version.clone()));
                    app.version = meta.version;
                    app_changed = true;
                }
                if let Some(real_time) =
                    yezi_scanner::AppScanner::detect_path_installed_at(&app.install_path)
                {
                    if real_time != app.installed_at && real_time > 0 {
                        app.installed_at = real_time;
                        app_changed = true;
                    }
                }
            } else {
                ghost_app_ids.push(app.app_id.clone());
            }
            if app_changed {
                updated.push(app.clone());
            }
            continue;
        }

        if app.is_self_managed() {
            let link = Path::new(yezi_scanner::version::unquote_path(&app.install_path));
            let Some(program) = yezi_scanner::linked::resolve(link) else {
                ghost_app_ids.push(app.app_id.clone());
                continue;
            };
            let version = (!program.version.is_empty()).then_some(program.version);
            if apply_static_version(app, version, &mut corrected_versions) {
                updated.push(app.clone());
            }
            continue;
        }

        if super::appx_receipt::is_installed(app) {
            // A package disappearing from the current user's registration does not
            // authorize a name-based Win32 rescan or removal of another user's files.
            #[cfg(windows)]
            {
                uncertain.push(app.app_id.clone());
            }
            continue;
        }
        let Ok(present) = installed_path_present(app) else {
            uncertain.push(app.app_id.clone());
            continue;
        };
        if !present {
            // 便携包的安装位置是确定的，不能把残留目录中任意 EXE 或系统同名软件认作原安装。
            if is_portable(app) {
                ghost_app_ids.push(app.app_id.clone());
                continue;
            }
            // A distro package can share the repository name with an unrelated
            // command (Orca IDE and GNOME Orca). Never rebind it by name.
            if app.install_method == "deb"
                || (cfg!(target_os = "linux") && app.install_method == "system_import")
            {
                ghost_app_ids.push(app.app_id.clone());
                continue;
            }
            if let Some(repaired_path) = resolve(app) {
                match replacement_present(app, Path::new(&repaired_path)) {
                    Ok(true) => {}
                    Ok(false) => {
                        ghost_app_ids.push(app.app_id.clone());
                        continue;
                    }
                    Err(_) => {
                        uncertain.push(app.app_id.clone());
                        continue;
                    }
                }
                app.install_path = repaired_path.clone();
                if app.uninstall_command.is_none() {
                    // 本轮已枚举过注册表（存在系统导入应用）时复用，不再逐个应用重扫卸载表。
                    app.uninstall_command = super::paths::resolve_uninstaller_command_in(
                        &app.app_name,
                        &app.app_id,
                        &repaired_path,
                        None,
                        registry_entries.as_deref(),
                    );
                }
                app_changed = true;
            } else {
                // 原路径失效且全盘嗅探找不到主程序：已被外部渠道卸载，视图中隐藏。
                ghost_app_ids.push(app.app_id.clone());
                continue;
            }
        }

        // 核对系统扫描源（Windows 注册表/Scoop/PE、macOS Info.plist、Linux desktop/包管理器/AppImage）的版本信息；
        // 无静态版本且主程序仍存在时，将存量 `auto` 归位为 `manual` 以便用户修正。
        if is_scanned_import(app) {
            let entries =
                registry_entries.get_or_insert_with(yezi_scanner::AppScanner::scan_system_apps);
            if reconcile_scanned_import_version(
                app,
                entries,
                yezi_scanner::AppScanner::read_exe_version,
                &mut corrected_versions,
            ) {
                app_changed = true;
            }
        }

        // 导入路径只盖当前时刻，此处按可执行文件反查真实安装时间（Windows 复用本轮注册表条目）。
        if app.install_method == "system_import" {
            let detected = if cfg!(target_os = "windows") {
                let entries =
                    registry_entries.get_or_insert_with(yezi_scanner::AppScanner::scan_system_apps);
                yezi_scanner::AppScanner::detect_installed_at_from_entries(
                    entries,
                    &app.install_path,
                )
            } else {
                yezi_scanner::AppScanner::detect_path_installed_at(&app.install_path)
            };
            if let Some(real_time) = detected {
                if real_time != app.installed_at && real_time > 0 {
                    app.installed_at = real_time;
                    app_changed = true;
                }
            }
        }

        if app_changed {
            updated.push(app.clone());
        }
    }

    InstalledRefresh {
        #[cfg(any(windows, feature = "deb-fixture"))]
        appx_observations: Default::default(),
        #[cfg(target_os = "linux")]
        deb_proofs: Default::default(),
        #[cfg(target_os = "linux")]
        rpm_observations: Default::default(),
        #[cfg(target_os = "linux")]
        rpm_missing: Default::default(),
        uncertain,
        updated,
        corrected_versions,
        ghost_app_ids,
    }
}

/// 刷新探测到的版本是否应覆盖记录：空探测结果（注册表与版本资源都没有）不得冲掉
/// 已有版本，否则手动探测出的版本会在下次刷新时丢失。
fn should_apply_detected_version(detected: &str, current: &str) -> bool {
    !detected.trim().is_empty() && !yezi_scanner::version::same_version(detected, current)
}

fn is_scanned_import(app: &InstalledApp) -> bool {
    app.install_method == "system_import" || app.asset_sha256 == "system_verified"
}

fn detect_static_version_for_import(
    entries: &[yezi_scanner::ScannedRawApp],
    app_name: &str,
    install_path: &str,
    read_exe: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    if let Some(v) =
        yezi_scanner::AppScanner::detect_installed_version(entries, install_path, &read_exe)
            .filter(|v| !v.trim().is_empty())
    {
        return Some(v);
    }
    let clean = yezi_scanner::version::unquote_path(install_path);
    if clean.is_empty() {
        return None;
    }
    let path = std::path::Path::new(clean);
    if path.is_file() {
        return read_exe(clean).filter(|v| !v.trim().is_empty());
    }
    if path.is_dir() {
        let config = yezi_scanner::ScanConfig::from(app_name);
        if let Some(exe) = yezi_scanner::AppScanner::find_exe_in_directory(path, &config) {
            return read_exe(&exe).filter(|v| !v.trim().is_empty());
        }
    }
    None
}

/// 核对导入应用的静态版本源（覆盖 Windows 注册表/Scoop/PE、macOS `Info.plist`、Linux desktop/包管理器/AppImage）：
/// 有静态版本时同步版本并标记为 `auto`；无静态版本且主程序仍存在时，将存量 `auto` 归位为 `manual`（不覆盖已有版本）。
fn reconcile_scanned_import_version(
    app: &mut InstalledApp,
    entries: &[yezi_scanner::ScannedRawApp],
    read_exe: impl Fn(&str) -> Option<String>,
    corrected_versions: &mut Vec<(String, String)>,
) -> bool {
    let detected =
        detect_static_version_for_import(entries, &app.app_name, &app.install_path, read_exe);
    apply_static_version(app, detected, corrected_versions)
}

fn apply_static_version(
    app: &mut InstalledApp,
    detected: Option<String>,
    corrected_versions: &mut Vec<(String, String)>,
) -> bool {
    let mut changed = false;
    if let Some(detected) = detected {
        if should_apply_detected_version(&detected, &app.version) {
            corrected_versions.push((app.app_id.clone(), detected.clone()));
            app.version = detected;
            changed = true;
        }
        if app.version_source != VersionSource::Auto {
            app.version_source = VersionSource::Auto;
            changed = true;
        }
    } else {
        let clean = yezi_scanner::version::unquote_path(&app.install_path);
        if !clean.is_empty()
            && std::path::Path::new(clean).exists()
            && app.version_source == VersionSource::Auto
        {
            app.version_source = VersionSource::Manual;
            changed = true;
        }
    }
    changed
}

/// 路径是否像下载临时目录或安装包（直接运行会调起安装向导），启动与探测版本都不碰它。
pub(crate) fn is_temp_installer_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.contains(r"\temp\")
        || lower.contains(r"/temp/")
        || [
            "-setup.exe",
            "_setup.exe",
            "-installer.exe",
            ".msi",
            ".dmg",
            ".deb",
            ".rpm",
        ]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

/// Direct portable programs resolve sibling resources from their own directory.
pub fn direct_executable_command(exe_path: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(exe_path);
    command.current_dir(
        exe_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")),
    );
    command
}

fn spawn_in_parent_dir(exe_path: &Path, err_ctx: &str) -> Result<(), String> {
    direct_executable_command(exe_path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{}: {}", err_ctx, e))
}

fn launch_services_handoff(
    path: &Path,
    run: &mut impl FnMut(&mut std::process::Command) -> std::io::Result<std::process::ExitStatus>,
) -> Result<(), String> {
    // An absolute argument is never an option. Use the OS executable, not a
    // similarly named command found on PATH. Do not pass -W: it waits for the
    // *app* to quit, whereas only the Launch Services acknowledgement matters.
    let target = std::path::absolute(path).map_err(|err| format!("无法核实启动路径：{err}"))?;
    let mut command = std::process::Command::new("/usr/bin/open");
    if let Some(parent) = target.parent() {
        command.current_dir(parent);
    }
    command.arg(target);
    let status = run(&mut command).map_err(|err| format!("无法请求 macOS 启动应用程序：{err}"))?;
    match status.code() {
        Some(0) => Ok(()),
        Some(_) => Err(format!(
            "macOS 未接受启动请求（{status}）。请从访达打开应用，查看系统提示后重试。"
        )),
        None => {
            // `open` was ended by a signal after dispatching; the app may well
            // be running. Not seeing the acknowledgement is no launch failure.
            log::info!(target: "installer", "Launch Services handoff ended without an exit code ({status})");
            Ok(())
        }
    }
}

/// A package-manager check that cannot confirm the entry right now does not
/// stop an existing program at the recorded path from starting.
#[cfg(target_os = "linux")]
fn launch_recorded_entry(app: &InstalledApp, error: crate::AppError) -> AppResult<bool> {
    let path = Path::new(app.install_path.trim().trim_matches('"'));
    if !path.is_absolute()
        || !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        || !yezi_scanner::AppScanner::has_exec_permission(path)
    {
        return Err(error);
    }
    log::info!(target: "installer", "package entry check failed ({error}); starting the recorded program");
    spawn_in_parent_dir(path, "启动应用程序失败")?;
    Ok(true)
}

/// 解析并启动应用主程序（阻塞；须在阻塞线程池调用）：记录路径直启 → 真实路径探测 →
/// 便携目录 → Windows 桌面快捷方式 → Linux desktop Exec / PATH；探测命中的新路径回写记录。
pub fn launch_installed_app(state: &dyn InstallerHost, app_id: &str) -> AppResult<bool> {
    launch_installed_app_with(state, app_id, cfg!(target_os = "macos"), |command| {
        command.status()
    })
}

fn launch_installed_app_with(
    state: &dyn InstallerHost,
    app_id: &str,
    use_launch_services: bool,
    mut run_open: impl FnMut(&mut std::process::Command) -> std::io::Result<std::process::ExitStatus>,
) -> AppResult<bool> {
    let mut launch = |path: &Path, context: &str| {
        if use_launch_services {
            launch_services_handoff(path, &mut run_open)
        } else {
            spawn_in_parent_dir(path, context)
        }
    };
    let guard = state.install_locks().try_acquire(app_id)?;
    // A packaged app starts through its application identity. When the bound
    // identity cannot be confirmed, the shell's AppsFolder entry or the
    // recorded executable path is used instead of refusing to start.
    #[cfg(windows)]
    {
        let db = state.db()?;
        if let Some(packaged) = db
            .get_managed_record(app_id)?
            .filter(super::appx_receipt::is_installed)
        {
            let binding = super::appx_receipt::Binding::load(&db, &packaged);
            drop(db);
            if let Some(binding) = binding {
                guard.lock_installed(&packaged)?;
                if let Some(aumid) = binding.aumid() {
                    let launched = binding
                        .expected
                        .product
                        .strip_prefix("appx:")
                        .ok_or_else(|| crate::AppError::new("缺少包族信息"))
                        .and_then(|family| {
                            super::platform::windows::appx_native::launch(
                                family,
                                &binding.expected.publisher,
                                &binding.full,
                                &aumid,
                                Path::new(&packaged.install_path),
                            )
                            .map_err(Into::into)
                        });
                    match launched {
                        Ok(()) => return Ok(true),
                        Err(error) => {
                            log::info!(target: "installer", "packaged launch check failed ({error}); using AppsFolder");
                            let explorer = Path::new(&super::platform::windows::system_dir()?)
                                .parent()
                                .ok_or("无法确认系统目录")?
                                .join("explorer.exe");
                            std::process::Command::new(explorer)
                                .arg(format!("shell:AppsFolder\\{aumid}"))
                                .spawn()
                                .map_err(|e| format!("无法启动 Windows 应用：{e}"))?;
                            return Ok(true);
                        }
                    }
                }
            }
        }
    }
    let (installed_app_opt, revision) = {
        let db = state.db()?;
        db.in_write_scope(|| {
            Ok((
                db.get_installed_app(app_id)?,
                db.installation_revision(app_id)?,
            ))
        })?
    };
    if let Some(app) = &installed_app_opt {
        guard.lock_installed(app)?;
        super::protected::check_entry_owner(app)?;
    }
    if let Some(app) = installed_app_opt.as_ref().filter(|a| a.is_self_managed()) {
        let link = Path::new(yezi_scanner::version::unquote_path(&app.install_path));
        let program =
            yezi_scanner::linked::resolve(link).ok_or("程序链接已失效，请刷新已安装列表")?;
        // 启动解析过的本体，避免启动时再次跟随可能已切换的链接。
        guard.lock_path(&program.target)?;
        launch(&program.target, "启动应用程序失败")?;
        return Ok(true);
    }

    let (app_name, target_path, catalog_repo) = if let Some(ref app) = installed_app_opt {
        #[cfg(target_os = "linux")]
        if app.install_method == "rpm" {
            let binding = {
                let db = state.db()?;
                super::rpm_deployment::InventoryBinding::load(&db, app)?
            };
            let Some(path) = binding
                .as_ref()
                .and_then(|b| b.exact_launch_entry(Default::default()))
            else {
                return launch_recorded_entry(
                    app,
                    "无法核实 RPM 包的程序入口，请从系统软件包管理器核对".into(),
                );
            };
            if state.db()?.installation_revision(app_id)? != revision {
                return Err("安装状态已变更，请重新打开".into());
            }
            // No chmod, installer replay or same-name filesystem discovery.
            spawn_in_parent_dir(Path::new(path), "启动 RPM 应用程序失败")?;
            return Ok(true);
        }
        #[cfg(target_os = "linux")]
        if app.install_method == "deb"
            || (app.install_method == "system_import" && {
                let db = state.db()?;
                receipt(&db, app)?
                    .as_deref()
                    .is_some_and(|r| super::deb::Identity::parse(r).is_ok())
            })
        {
            return super::deb::launch(state, app)
                .or_else(|error| launch_recorded_entry(app, error));
        }
        #[cfg(target_os = "linux")]
        super::deb::guard_legacy_import(state, app)?;
        let clean_path = app.install_path.trim().trim_matches('"').to_string();
        if yezi_scanner::NodePm::from_method(&app.install_method).is_some() {
            super::node_pm::launch_managed_cli(app)?;
            return Ok(true);
        }
        (app.app_name.clone(), clean_path, None)
    } else if state.db()?.get_managed_record(app_id)?.is_some_and(|a| {
        a.is_self_managed()
            || is_portable(&a)
            || a.install_method == "deb"
            || (cfg!(target_os = "linux")
                && matches!(a.install_method.as_str(), "rpm" | "system_import"))
    }) {
        // Hidden records still own the catalog id; discovery by name can launch another package.
        return Err("原程序入口已失效，请刷新已安装列表".into());
    } else if let Some(c) = state.get_catalog_item(app_id) {
        let p = yezi_scanner::AppScanner::resolve_installed_app_path(&c.name, &c.id, Some(&c.repo))
            .unwrap_or_default();
        (c.name, p, Some(c.repo))
    } else {
        return Err(format!("未找到已安装或管理的应用: {}", app_id).into());
    };

    let path_obj = std::path::Path::new(&target_path);
    // 临时下载目录中的安装包不直启，避免误重新调起安装向导。
    let is_temp_installer = is_temp_installer_path(&target_path);

    if !is_temp_installer {
        if use_launch_services
            && ((path_obj.is_dir()
                && path_obj
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("app")))
                || path_obj.is_file())
        {
            launch(path_obj, "启动 macOS 应用程序失败")?;
            return Ok(true);
        }

        if path_obj.is_file() {
            let ext = path_obj
                .extension()
                .map_or("", |e| e.to_str().unwrap_or(""));
            if ext.eq_ignore_ascii_case("lnk") {
                #[cfg(target_os = "windows")]
                {
                    std::process::Command::new("explorer.exe")
                        .arg(&target_path)
                        .spawn()
                        .map_err(|e| format!("调起快捷方式失败: {}", e))?;
                    return Ok(true);
                }
            } else if ext.eq_ignore_ascii_case("exe") {
                launch(path_obj, "启动应用程序失败")?;
                return Ok(true);
            } else if ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("ps1") {
                super::node_pm::launch_cli_in_terminal(&super::node_pm::CliLaunch::Script(
                    path_obj.to_path_buf(),
                ))?;
                return Ok(true);
            } else {
                // .desktop 交给下方 Exec 解析直启，不把桌面文件当二进制执行。
                #[cfg(target_os = "linux")]
                {
                    if !ext.eq_ignore_ascii_case("desktop") {
                        let _ = std::process::Command::new("chmod")
                            .arg("+x")
                            .arg(path_obj)
                            .status();
                        spawn_in_parent_dir(path_obj, "启动 Linux 应用程序失败")?;
                        return Ok(true);
                    }
                }
            }
        }
    }

    if installed_app_opt.as_ref().is_some_and(is_portable) {
        // 早期便携记录可能保存的是目录，只允许在该目录内解析入口。
        if !is_temp_installer && path_obj.is_dir() {
            if let Some(entry) = program_entry(path_obj, &app_name, app_id)? {
                guard.lock_path(&entry)?;
                launch(&entry, "启动便携版失败")?;
                return Ok(true);
            }
        }
        return Err("原便携程序入口已失效，请刷新已安装列表".into());
    }
    if installed_app_opt.as_ref().is_some_and(|a| {
        a.install_method == "deb"
            || (cfg!(target_os = "linux") && a.install_method == "system_import")
    }) {
        return Err("原 deb 的程序入口已失效，请刷新已安装列表".into());
    }
    // 探测真实可执行路径
    let candidate_exe = yezi_scanner::AppScanner::resolve_installed_app_path(
        &app_name,
        app_id,
        catalog_repo.as_deref(),
    )
    .or_else(|| {
        yezi_scanner::AppScanner::resolve_executable_path(
            if target_path.is_empty() {
                None
            } else {
                Some(&target_path)
            },
            None,
            &app_name,
        )
    });
    if let Some(exe_str) = candidate_exe {
        let exe_path = std::path::Path::new(&exe_str);
        if exe_path.is_file() {
            guard.lock_path(exe_path)?;
            launch(exe_path, "启动应用程序失败")?;
            backfill_install_path(
                state,
                &installed_app_opt,
                revision,
                &guard,
                &target_path,
                &exe_str,
            );
            return Ok(true);
        }
    }

    // 仅查清单或完整 ID 哈希能确认的目录。
    for portable_dir in yezi_scanner::paths::id_bound_dirs(app_id, None) {
        if !portable_dir.is_dir() {
            continue;
        }
        if let Some(exe_str) = yezi_scanner::AppScanner::resolve_executable_path(
            Some(&portable_dir.to_string_lossy()),
            None,
            &app_name,
        ) {
            let exe_path = std::path::Path::new(&exe_str);
            if exe_path.is_file() {
                launch(exe_path, "启动便携版失败")?;
                return Ok(true);
            }
        }
    }

    #[cfg(target_os = "windows")]
    if let Some(lnk) = super::paths::find_desktop_shortcut(&app_name, app_id) {
        std::process::Command::new("explorer.exe")
            .arg(lnk.to_string_lossy().to_string())
            .spawn()
            .map_err(|e| format!("通过快捷方式启动失败: {}", e))?;
        return Ok(true);
    }

    // Linux 兜底：desktop Exec 或 PATH 查找并启动。
    #[cfg(target_os = "linux")]
    {
        let catalog_ids = state
            .get_catalog_item(app_id)
            .map(|cat| cat.get_native_identifiers())
            .unwrap_or_default();
        let (_, bare_names) = yezi_scanner::AppScanner::linux_candidate_names(
            &catalog_ids,
            &[app_name.clone(), app_id.to_string()],
        );
        for found in super::paths::linux_binary_candidates(&bare_names) {
            let exe_path = std::path::Path::new(&found);
            if !exe_path.is_file() {
                continue;
            }
            guard.lock_path(exe_path)?;
            spawn_in_parent_dir(exe_path, &format!("启动失败 ({})", found))?;
            backfill_install_path(
                state,
                &installed_app_opt,
                revision,
                &guard,
                &target_path,
                &found,
            );
            return Ok(true);
        }

        // 记录路径为空时给出可排查的候选路径。
        if target_path.is_empty() {
            let hints: Vec<String> = [app_name.as_str(), app_id]
                .into_iter()
                .filter_map(|cand| {
                    let base = cand
                        .rsplit('/')
                        .next()
                        .unwrap_or(cand)
                        .trim()
                        .to_lowercase();
                    let p = std::path::PathBuf::from("/usr/bin").join(&base);
                    (base.len() >= 2 && p.is_file()).then(|| p.to_string_lossy().to_string())
                })
                .collect();
            let hint_text = if hints.is_empty() {
                "（已尝试 PATH/which、/usr/bin/<名称>、/opt/<名称>/* 与 *.desktop Exec，均未命中）"
                    .to_string()
            } else {
                format!("（发现候选: {}，但嗅探未通过校验）", hints.join(", "))
            };
            return Err(format!(
                "未能定位到该软件的可执行程序。\n记录路径: 无 {}\n应用: {} ({})\n建议检查软件是否已被重命名或移动位置，或重新扫描添加。",
                hint_text, app_name, app_id
            ).into());
        }
    }

    Err(format!(
        "未能定位到该软件的可执行程序。\n记录路径: {}\n建议检查软件是否已被重命名或移动位置，或重新扫描添加。",
        if target_path.is_empty() { "无" } else { &target_path }
    ).into())
}

#[cfg(test)]
#[path = "managed_tests.rs"]
mod tests;

#[cfg(any(windows, target_os = "linux"))]
pub fn save_receipt(db: &Database, app: &InstalledApp, receipt: &str) -> rusqlite::Result<()> {
    db.exec_write(
        "INSERT OR REPLACE INTO installer_evidence VALUES (?1,?2,?3,?4)",
        rusqlite::params![app.app_id, app.installed_at, app.install_path, receipt],
    )?;
    if db.exec_write("INSERT OR REPLACE INTO receipt_bindings SELECT app_id,installation_id,generation FROM installation_instances WHERE app_id=?1", [&app.app_id])? != 1 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}
#[cfg(any(windows, target_os = "linux"))]
pub(super) fn receipt(db: &Database, app: &InstalledApp) -> rusqlite::Result<Option<String>> {
    let raw: Option<String> = db.query_scalar_opt(
        "SELECT receipt FROM installer_evidence WHERE app_id=?1",
        [&app.app_id],
    )?;
    let Some(receipt) = raw else {
        if db.record_exists(
            "SELECT 1 FROM receipt_bindings WHERE app_id=?1",
            [&app.app_id],
        )? {
            return Err(rusqlite::Error::InvalidQuery);
        }
        return Ok(None);
    };
    if !db.record_exists(
        "SELECT 1 FROM installer_evidence JOIN receipt_bindings USING(app_id)
         JOIN installation_instances USING(app_id,installation_id,generation)
         WHERE app_id=?1 AND installed_at=?2 AND path=?3",
        rusqlite::params![app.app_id, app.installed_at, app.install_path],
    )? {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(Some(receipt))
}
