use crate::models::InstalledApp;
use crate::{AppResult, AppState};
use std::sync::Arc;

/// Existing cards hydrate only their visible IDs from fresh, public local release
/// metadata. Host tool presence is probed once per batch; no process or remote
/// lookup is started per card. Missing or stale facts stay unknown.
pub async fn cached_card_actions(
    state: Arc<AppState>,
    ids: Vec<String>,
) -> AppResult<std::collections::HashMap<String, crate::models::ActionAvailability>> {
    if ids.len() > 128 {
        return Err("安装能力查询最多 128 个应用".into());
    }
    let ids: Vec<_> = ids
        .iter()
        .filter_map(|s| super::require_app_id(s).ok())
        .collect();
    crate::installer::run_blocking(move || {
        use crate::installer::InstallerHost;
        let (details, ttl, bound_rpms) = {
            let db = state.db()?;
            (
                db.get_app_detail_summaries_batch(&ids, true)?,
                db.get_detail_cache_ttl_minutes().saturating_mul(60),
                ids.iter()
                    .map(|id| {
                        Ok((
                            id.clone(),
                            db.get_managed_record(id)?
                                .is_some_and(|r| r.install_method == "rpm"),
                        ))
                    })
                    .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?,
            )
        };
        let now = yezi_model::now_secs();
        let env = state.install_environment();
        let host = crate::installer::local_target_host();
        Ok(details
            .into_iter()
            .filter_map(|(id, detail)| {
                if detail.is_private
                    || detail
                        .cached_at
                        .is_none_or(|ts| ts <= 0 || ts > now || (ttl >= 0 && now - ts >= ttl))
                {
                    return None;
                }
                if bound_rpms.get(&id) == Some(&true) && !env.permits_bound_rpm_update() {
                    return Some((
                        crate::forge::canonical_lookup_id(&id),
                        crate::models::ActionAvailability::RequiresSystemRpmUpdate,
                    ));
                }
                let actions: Vec<_> = detail
                    .releases
                    .iter()
                    .map(|a| env.actions(a, host).install)
                    .collect();
                let action = actions
                    .iter()
                    .copied()
                    .find(|v| v.can_attempt())
                    .or_else(|| {
                        actions.iter().copied().find(|v| {
                            !matches!(v, crate::models::ActionAvailability::WrongPlatform)
                        })
                    })
                    .or_else(|| actions.first().copied())?;
                Some((crate::forge::canonical_lookup_id(&id), action))
            })
            .collect())
    })
    .await?
}

/// 已安装应用列表（含路径自愈、导入版本更正与幽灵隐藏）。
pub async fn get_installed_apps(state: &Arc<AppState>) -> AppResult<Vec<InstalledApp>> {
    let _scan = state.inventory_scan.lock().await;
    #[cfg(target_os = "linux")]
    {
        let state = Arc::clone(state);
        crate::installer::run_blocking(move || -> AppResult<()> {
            if !state.db()?.deb_pending_intents()?.is_empty() {
                crate::installer::startup::refresh_deb(state.as_ref())?;
            }
            Ok(())
        })
        .await??;
    }
    read_inventory(state, Default::default()).await
}

#[cfg(test)]
pub(crate) async fn get_installed_apps_with_external_evidence(
    state: &AppState,
    reader: crate::installer::engine::ExternalEvidenceReader,
) -> AppResult<Vec<InstalledApp>> {
    let _guard = state.inventory_scan.lock().await;
    read_inventory(state, reader).await
}

async fn read_inventory(
    state: &AppState,
    reader: crate::installer::engine::ExternalEvidenceReader,
) -> AppResult<Vec<InstalledApp>> {
    if let Err(err) = crate::installer::engine::recheck_pending_external(state, reader).await {
        log::warn!("读取待核对安装记录失败：{err}");
    }
    crate::installer::managed::load_inventory_with_external_evidence(state, reader).await
}

/// 本机安装清单，保留安装路径、卸载命令等原始字段；不属于可导入的用户数据备份。
pub async fn installed_inventory_json(state: &Arc<AppState>) -> AppResult<Option<String>> {
    inventory_json(get_installed_apps(state).await?)
}

fn inventory_json(apps: Vec<InstalledApp>) -> AppResult<Option<String>> {
    if apps.is_empty() {
        return Ok(None);
    }
    let exported_at = time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|e| crate::AppError::new(e.to_string()))?;
    let payload = serde_json::json!({
        "app": "YeZi",
        "exported_at": exported_at,
        "installed_count": apps.len(),
        "apps": apps,
    });
    serde_json::to_string_pretty(&payload)
        .map(Some)
        .map_err(|e| crate::AppError::new(e.to_string()))
}

/// 手动探测单个应用的版本：运行其主程序的 `--version` 并写回安装记录，返回探测到的版本号。
/// 仅由用户在无静态版本源的应用上显式触发，扫描与刷新从不调用（ADR-0033）。
pub async fn probe_app_version(state: &AppState, app_id: String) -> AppResult<String> {
    let app_id = super::require_app_id(&app_id)?;
    crate::installer::version_probe::probe_installed_version(state, &app_id).await
}

/// 手动设置或清空单个无静态版本源应用的版本号，并返回写回后的版本号。
pub async fn set_app_version(
    state: &Arc<AppState>,
    app_id: String,
    version: String,
) -> AppResult<String> {
    let app_id = super::require_app_id(&app_id)?;
    let state = Arc::clone(state);
    crate::installer::run_blocking(move || {
        let guard = state.install_locks.try_acquire(&app_id)?;
        let app = state.db()?.get_installed_app(&app_id)?;
        if let Some(app) = app {
            guard.lock_installed(&app)?;
            guard.invalidate()?;
        }
        let db = state.db()?;
        crate::installer::managed::set_installed_version(&db, &app_id, &version).map_err(Into::into)
    })
    .await?
}

/// 启动应用：在阻塞线程池中解析可执行路径并启动进程。
pub async fn launch_app(state: Arc<AppState>, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    crate::installer::run_blocking(move || {
        crate::installer::managed::launch_installed_app(state.as_ref(), &app_id)
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_is_not_a_user_backup_and_empty_does_not_overwrite_files() {
        assert!(inventory_json(vec![]).unwrap().is_none());
        let app = InstalledApp {
            app_id: "acme/widget".into(),
            app_name: "Widget".into(),
            version: "1".into(),
            version_source: Default::default(),
            installed_at: 1,
            install_method: "portable".into(),
            install_scope: None,
            install_path: "/private/widget".into(),
            asset_name: "widget".into(),
            asset_sha256: String::new(),
            uninstall_command: Some("remove-widget".into()),
            icon: None,
            icon_bg: None,
        };
        let expected = serde_json::to_value(&app).unwrap();
        let raw = inventory_json(vec![app]).unwrap().unwrap();
        let doc: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(doc.as_object().unwrap().len(), 4);
        assert_eq!(doc["app"], "YeZi");
        assert_eq!(doc["installed_count"], 1);
        assert_eq!(doc["apps"][0], expected);
        time::OffsetDateTime::parse(
            doc["exported_at"].as_str().unwrap(),
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap();
    }
}
