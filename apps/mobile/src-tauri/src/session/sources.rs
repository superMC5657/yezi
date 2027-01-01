use super::{Reply, SessionState, SyncCatalogResult};
use yezi_core::services::CatalogSources;

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct SyncReport {
    #[serde(flatten)]
    pub(super) result: SyncCatalogResult,
    pub(super) source_revision: u64,
    pub(super) documents_only: bool,
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn acknowledge_catalog(session: SessionState<'_>, token: u64) -> Reply<bool> {
    Ok(session
        .running()
        .await?
        .acknowledge_startup_catalog_sync(token))
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn catalog_sources(session: SessionState<'_>) -> Reply<CatalogSources> {
    session.local(|core| core.catalog().catalog_sources()).await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn pick_catalog_document(
    app: tauri::AppHandle,
    session: SessionState<'_>,
) -> Reply<Option<String>> {
    let picked = crate::device::invoke(&app, "pickCatalogDocument", serde_json::json!({}))
        .await
        .ok_or("document_unavailable")?;
    let Some(key) = picked.get("key").and_then(|x| x.as_str()) else {
        return Ok(None);
    };
    // Re-selecting a saved source renews a revoked grant without discarding its snapshot.
    let list = session
        .local(|core| core.catalog().catalog_sources())
        .await?;
    if list.sources.iter().flatten().any(|item| item == key)
        && !grant(&app, "retainCatalogDocument", key).await
    {
        return Err("document_unavailable");
    }
    Ok(Some(key.to_owned()))
}

#[cfg(target_os = "android")]
pub(super) async fn read_document(app: tauri::AppHandle, key: String) -> Option<Vec<u8>> {
    use std::{
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, SystemTime},
    };
    use tauri::Manager;
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    let receipt = format!(
        "{}-{}",
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_nanos(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let path = app
        .path()
        .app_cache_dir()
        .ok()?
        .join(format!("catalog-{receipt}.tmp"));
    std::fs::File::create_new(&path).ok()?;
    let scratch = Scratch(path);
    tokio::time::timeout(
        Duration::from_secs(10),
        crate::device::invoke(
            &app,
            "readCatalogDocument",
            serde_json::json!({"key":key, "receipt":receipt}),
        ),
    )
    .await
    .ok()??;
    tokio::task::spawn_blocking(move || std::fs::read(&scratch.0).ok())
        .await
        .ok()?
}

#[cfg(target_os = "android")]
async fn grant(app: &tauri::AppHandle, command: &'static str, key: &str) -> bool {
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        crate::device::invoke(app, command, serde_json::json!({"key":key})),
    )
    .await
    .ok()
    .flatten()
    .is_some()
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn save_catalog_sources(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    session: SessionState<'_>,
    revision: u64,
    sources: Vec<String>,
    confirmed: bool,
) -> Reply<CatalogSources> {
    // Only a successful commit retires prior grants.
    static WRITES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _write = WRITES.lock().await;
    let before = session
        .local(|core| core.catalog().catalog_sources())
        .await?;
    if revision != before.revision {
        return Err("sources_changed");
    }
    let previous = before.sources.unwrap_or_default();
    let documents = |list: &[String]| -> Vec<String> {
        list.iter()
            .map(|key| key.trim())
            .filter(|key| key.starts_with("document:"))
            .map(str::to_owned)
            .collect()
    };
    let added: Vec<_> = documents(&sources)
        .into_iter()
        .filter(|key| !previous.contains(key))
        .collect();
    if !added.is_empty() && !confirmed {
        return Err("unconfirmed");
    }
    #[cfg(target_os = "android")]
    let mut retained = Vec::new();
    #[cfg(target_os = "android")]
    for key in &added {
        // A timed-out Android invocation can still retain the grant. The native
        // grant queue processes its rollback after the original request.
        retained.push(key.as_str());
        if !grant(&app, "retainCatalogDocument", key).await {
            for other in retained {
                grant(&app, "rollbackCatalogDocument", other).await;
            }
            return Err("document_unavailable");
        }
    }
    let saved = session
        .local(move |core| {
            core.catalog()
                .save_document_sources(revision, sources, confirmed)
        })
        .await;
    #[cfg(target_os = "android")]
    match &saved {
        Ok(value) => {
            for key in documents(&previous) {
                if !value
                    .sources
                    .as_ref()
                    .is_some_and(|items| items.contains(&key))
                {
                    grant(&app, "releaseCatalogDocument", &key).await;
                }
            }
        }
        Err(_) => {
            for key in retained {
                grant(&app, "rollbackCatalogDocument", key).await;
            }
        }
    }
    saved
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::session::{snapshot, Refresh, Session};
    use std::time::Duration;

    #[tokio::test]
    async fn saves_only_confirmed_sources_and_old_ack_does_not_clear_new_notification() {
        let root = tempfile::tempdir().unwrap();
        let paths = (root.path().to_owned(), root.path().join("cache"));
        let session = Session::default();
        let core = session.open(move || Ok(paths), || {}).await.unwrap();
        let revision = catalog_sources(&session).await.unwrap().revision;
        let source = "https://fixture.invalid/catalog.json".to_string();
        assert!(
            save_catalog_sources(&session, revision, vec![source.clone()], false)
                .await
                .is_err()
        );
        assert!(save_catalog_sources(
            &session,
            revision,
            vec!["content://test/document".into()],
            true
        )
        .await
        .is_err());
        let saved = save_catalog_sources(&session, revision, vec![source], true)
            .await
            .unwrap();
        assert!(saved.revision > revision);
        assert_eq!(
            save_catalog_sources(&session, revision, vec![], false)
                .await
                .unwrap_err(),
            "sources_changed"
        );
        let first = session
            .refresh(
                Refresh::Startup,
                Duration::from_secs(2),
                |core, _| async move {
                    core.catalog().notify_catalog_synced(true);
                    Ok(SyncCatalogResult {
                        updated: true,
                        all_failed: false,
                        failed_sources: 0,
                        failures: vec![],
                        count: 1,
                        graduated: vec![],
                        message: String::new(),
                    })
                },
            )
            .await
            .unwrap();
        assert!(first.result.updated);
        assert_eq!(first.source_revision, saved.revision);
        core.settings()
            .save_setting("catalog_source_urls", "[]")
            .unwrap();
        let second = session
            .refresh(Refresh::Startup, Duration::from_secs(2), |_, _| async {
                Ok(SyncCatalogResult {
                    updated: false,
                    all_failed: false,
                    failed_sources: 0,
                    failures: vec![],
                    count: 2,
                    graduated: vec![],
                    message: String::new(),
                })
            })
            .await
            .unwrap();
        assert!(second.source_revision > first.source_revision);
        assert_eq!(second.result.count, 2);
        let stale = snapshot(&core)
            .await
            .unwrap()
            .startup_catalog_sync_token
            .unwrap();
        core.catalog().notify_catalog_synced(true);
        assert!(!acknowledge_catalog(&session, stale).await.unwrap());
        let fresh = snapshot(&core)
            .await
            .unwrap()
            .startup_catalog_sync_token
            .unwrap();
        assert!(fresh > stale);
        assert!(acknowledge_catalog(&session, fresh).await.unwrap());
        assert!(!acknowledge_catalog(&session, fresh).await.unwrap());
        assert!(session.shutdown().await);
    }
}
