use crate::installer::InstallEngine;
use crate::{AppResult, AppState};
use tauri::State;

#[tauri::command(rename_all = "camelCase")]
pub async fn uninstall_app(state: State<'_, AppState>, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    InstallEngine::uninstall(&state, &app_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub fn unmanage_app(state: State<'_, AppState>, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    let db = state.db()?;
    Ok(crate::installer::managed::remove_managed(&db, &app_id)?)
}

#[cfg(test)]
mod id_guard_tests {
    #[test]
    fn unmanage_rejects_unparseable_id() {
        assert!(crate::commands::require_app_id("").is_err());
        assert!(crate::commands::require_app_id("   ").is_err());
        assert!(crate::commands::require_app_id("not a valid id !!!").is_err());
    }

    #[test]
    fn unmanage_normalizes_to_canonical_id() {
        assert_eq!(
            crate::commands::require_app_id("Owner/Repo").unwrap(),
            "owner/repo"
        );
        assert_eq!(
            crate::commands::require_app_id("https://github.com/Owner/Repo").unwrap(),
            "owner/repo"
        );
    }
}
