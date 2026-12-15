use crate::installer::InstallEngine;
use crate::{AppResult, AppState};

pub async fn uninstall_app(state: &AppState, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    InstallEngine::uninstall(state, &app_id).await
}

pub fn revoke_review(state: &AppState, token: String) -> bool {
    crate::installer::leftovers::revoke(state, &token)
}

pub fn uninstall_history_page(
    state: &AppState,
    offset: u32,
    count: u32,
) -> AppResult<Vec<UninstallHistory>> {
    crate::installer::leftovers::history_page(state, offset, count)
}

pub fn uninstall_history(state: &AppState) -> AppResult<Vec<UninstallHistory>> {
    crate::installer::leftovers::history(state)
}
pub async fn rescan_leftovers(state: &AppState, id: String) -> AppResult<UninstallOutcome> {
    crate::installer::leftovers::rescan(state, id).await
}
pub use crate::installer::actions::{ActionPreview, LifecycleAction};
pub use crate::installer::leftovers::{
    Candidate as UninstallCandidate, CandidateKind, EvidenceState,
};

pub fn preview_single_file(dir: String, file_name: String) -> AppResult<String> {
    Ok(crate::installer::single_file::preview(&dir, &file_name)?)
}

pub async fn preview_action(
    state: &std::sync::Arc<AppState>,
    id: String,
    action: LifecycleAction,
) -> AppResult<ActionPreview> {
    let state = state.clone();
    crate::installer::run_blocking(move || {
        crate::installer::actions::preview(state.as_ref(), id, action)
    })
    .await?
}

pub async fn apply_action(state: &std::sync::Arc<AppState>, token: String) -> AppResult<()> {
    let state = state.clone();
    tokio::spawn(async move { crate::installer::actions::apply(state.as_ref(), token).await })
        .await
        .map_err(|e| crate::AppError::new(e.to_string()))?
}

pub async fn launch_terminal(
    state: &std::sync::Arc<AppState>,
    app_id: String,
    work_dir: Option<String>,
) -> AppResult<()> {
    let state = state.clone();
    let id = super::require_app_id(&app_id)?;
    crate::installer::run_blocking(move || {
        crate::installer::tools::launch_terminal(state.as_ref(), &id, work_dir)
    })
    .await?
}

pub use crate::installer::leftovers::{
    History as UninstallHistory, Outcome as UninstallOutcome, Report as CleanupReport,
};

pub async fn uninstall_reviewed(
    state: &std::sync::Arc<AppState>,
    app_id: String,
    token: Option<String>,
    purge: bool,
) -> AppResult<UninstallOutcome> {
    let id = super::require_app_id(&app_id)?;
    let state = state.clone();
    tokio::spawn(async move {
        InstallEngine::uninstall_reviewed(state.as_ref(), &id, token, purge).await
    })
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))?
}

pub async fn clean_leftovers(
    state: &std::sync::Arc<AppState>,
    token: String,
    selected: Vec<usize>,
) -> AppResult<CleanupReport> {
    let state = state.clone();
    tokio::spawn(async move {
        crate::installer::leftovers::clean(state.as_ref(), token, selected).await
    })
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))?
}

pub fn unmanage_app(state: &AppState, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    let _lock = state.install_locks.try_acquire(&app_id)?;
    let db = state.db()?;
    if let Some(app) = db.get_managed_record(&app_id)? {
        crate::installer::tools::require_path_detached(&db, &db.installation(&app_id)?)?;
        _lock.lock_installed(&app)?;
        _lock.invalidate()?;
    }
    Ok(crate::installer::managed::remove_managed(&db, &app_id)?)
}

#[cfg(test)]
mod id_guard_tests {
    #[test]
    fn unmanage_rejects_unparseable_id() {
        assert!(crate::services::require_app_id("").is_err());
        assert!(crate::services::require_app_id("   ").is_err());
        assert!(crate::services::require_app_id("not a valid id !!!").is_err());
    }

    #[test]
    fn unmanage_normalizes_to_canonical_id() {
        assert_eq!(
            crate::services::require_app_id("Owner/Repo").unwrap(),
            "owner/repo"
        );
        assert_eq!(
            crate::services::require_app_id("https://github.com/Owner/Repo").unwrap(),
            "owner/repo"
        );
    }
}
