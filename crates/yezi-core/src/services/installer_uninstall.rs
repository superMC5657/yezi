use crate::installer::InstallEngine;
use crate::{AppResult, AppState};

pub async fn uninstall_app(state: &AppState, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    InstallEngine::uninstall(state, &app_id).await
}

pub fn uninstall_history(state: &AppState) -> AppResult<Vec<UninstallHistory>> {
    crate::installer::leftovers::history(state)
}
pub async fn rescan_leftovers(state: &AppState, id: String) -> AppResult<UninstallOutcome> {
    crate::installer::leftovers::rescan(state, id).await
}
pub async fn restore_registry_backup(state: &AppState, id: String) -> AppResult<()> {
    crate::installer::leftovers::restore(state, id).await
}
pub use crate::installer::leftovers::{
    History as UninstallHistory, Outcome as UninstallOutcome, Report as CleanupReport,
};

pub async fn uninstall_reviewed(
    state: &AppState,
    app_id: String,
    token: Option<String>,
    purge: bool,
) -> AppResult<UninstallOutcome> {
    let id = super::require_app_id(&app_id)?;
    InstallEngine::uninstall_reviewed(state, &id, token, purge).await
}

pub async fn clean_leftovers(
    state: &AppState,
    token: String,
    selected: Vec<usize>,
) -> AppResult<CleanupReport> {
    crate::installer::leftovers::clean(state, token, selected).await
}

pub fn unmanage_app(state: &AppState, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    let _lock = state.install_locks.try_acquire(&app_id)?;
    let db = state.db()?;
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
