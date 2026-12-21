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
pub fn open_leftover_directory(state: &AppState, token: String, id: usize) -> AppResult<bool> {
    crate::installer::leftovers::open_directory(
        state,
        &token,
        id,
        super::installer_download::open_folder,
    )
}
pub use crate::installer::leftovers::KeptBackupCleanup;

/// Reports whether any retained `quarantine/` stores or `.yezi-…` upgrade backups exist.
pub async fn has_kept_backups(state: &std::sync::Arc<AppState>) -> AppResult<bool> {
    let state = state.clone();
    crate::installer::run_blocking(move || {
        crate::installer::leftovers::has_kept_backups(state.as_ref())
    })
    .await?
}

/// Deletes retained recovery copies in `quarantine/` stores and `.yezi-…` upgrade slots.
pub async fn clear_kept_backups(state: &std::sync::Arc<AppState>) -> AppResult<KeptBackupCleanup> {
    let state = state.clone();
    crate::installer::run_blocking(move || {
        crate::installer::leftovers::clear_kept_backups(state.as_ref())
    })
    .await?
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

pub async fn preview_file_consent(
    state: &std::sync::Arc<AppState>,
    app_id: String,
    action: LifecycleAction,
) -> AppResult<Option<ActionPreview>> {
    let id = super::require_app_id(&app_id)?;
    let state = state.clone();
    crate::installer::run_blocking(move || {
        crate::installer::tools::preview_file_consent(state.as_ref(), id, action)
    })
    .await?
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
    let worker = state.clone();
    state
        .durable(async move { crate::installer::actions::apply(worker.as_ref(), token).await })
        .await
}

pub use crate::installer::tools::ToolOptions;

pub async fn tool_options(
    state: &std::sync::Arc<AppState>,
    app_id: String,
) -> AppResult<ToolOptions> {
    let state = state.clone();
    let id = super::require_app_id(&app_id)?;
    crate::installer::run_blocking(move || crate::installer::tools::options(state.as_ref(), &id))
        .await?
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
    let worker = state.clone();
    state
        .durable(async move {
            InstallEngine::uninstall_reviewed(worker.as_ref(), &id, token, purge).await
        })
        .await
}

pub async fn clean_leftovers(
    state: &std::sync::Arc<AppState>,
    token: String,
    selected: Vec<usize>,
) -> AppResult<CleanupReport> {
    let worker = state.clone();
    state
        .durable(async move {
            crate::installer::leftovers::clean(worker.as_ref(), token, selected).await
        })
        .await
}

pub fn unmanage_app(state: &AppState, app_id: String) -> AppResult<bool> {
    let app_id = super::require_app_id(&app_id)?;
    let _lock = state.install_locks.try_acquire(&app_id)?;
    let db = state.db()?;
    if let Some(app) = db.get_managed_record(&app_id)? {
        // Forgetting is a database-only action, even when an independently
        // registered command was moved or replaced. Keep its recovery row.
        _lock.lock_installed(&app)?;
        _lock.invalidate()?;
    }
    Ok(crate::installer::managed::remove_managed(&db, &app_id)?)
}

#[cfg(test)]
mod id_guard_tests {
    #[test]
    fn unmanage_leaves_stale_command_and_pending_journal_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("missing");
        let entry = temp.path().join("user-command");
        std::fs::write(&entry, b"changed").unwrap();
        let db = crate::db::Database::open(temp.path().join("db")).unwrap();
        let app=serde_json::from_value(serde_json::json!({
            "app_id":"acme/tool","app_name":"Tool","install_path":target,"version":"1","installed_at":1,
            "install_method":"system_import","install_scope":"external_inplace","asset_name":"","asset_sha256":""
        })).unwrap();
        db.save_installed_app(&app).unwrap();
        let instance = db.installation("acme/tool").unwrap();
        db.exec_write(
            "INSERT INTO cli_paths VALUES(?1,?2,?3,'pending')",
            rusqlite::params![instance.installation_id, entry.to_str(), target.to_str()],
        )
        .unwrap();
        let state = crate::AppState::test_with_dir(
            db,
            crate::github::CatalogService::new_empty(),
            temp.path().into(),
        );
        let options = crate::installer::tools::options(&state, "acme/tool").unwrap();
        assert!(!options.terminal);
        assert_eq!(options.actions, [super::LifecycleAction::PathRemove]);
        assert!(crate::installer::tools::preview_file_consent(
            &state,
            "acme/tool".into(),
            super::LifecycleAction::AllowRemoval,
        )
        .is_err());
        assert!(super::unmanage_app(&state, "acme/tool".into()).unwrap());
        assert!(state
            .db()
            .unwrap()
            .record_exists(
                "SELECT 1 FROM cli_paths WHERE installation_id=?1 AND proof='pending'",
                [instance.installation_id]
            )
            .unwrap());
        assert_eq!(std::fs::read(entry).unwrap(), b"changed");
        assert!(!target.exists());
    }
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
