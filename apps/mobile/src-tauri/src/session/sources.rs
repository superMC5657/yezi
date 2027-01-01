use super::{Reply, Session, SessionState, SyncCatalogResult};
use std::future::Future;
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
    pick(&session, &app).await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grant {
    Retain,
    Rollback,
    Release,
}

trait Documents: Sync {
    fn select(&self) -> impl Future<Output = Reply<Option<String>>> + Send;
    fn grant(&self, action: Grant, key: &str) -> impl Future<Output = bool> + Send;
}

#[cfg(target_os = "android")]
impl Documents for tauri::AppHandle {
    async fn select(&self) -> Reply<Option<String>> {
        let picked = crate::device::invoke(self, "pickCatalogDocument", serde_json::json!({}))
            .await
            .ok_or("document_unavailable")?;
        Ok(picked
            .get("key")
            .and_then(|x| x.as_str())
            .map(str::to_owned))
    }

    async fn grant(&self, action: Grant, key: &str) -> bool {
        let command = match action {
            Grant::Retain => "retainCatalogDocument",
            Grant::Rollback => "rollbackCatalogDocument",
            Grant::Release => "releaseCatalogDocument",
        };
        tokio::time::timeout(
            std::time::Duration::from_secs(3),
            crate::device::invoke(self, command, serde_json::json!({"key":key})),
        )
        .await
        .ok()
        .flatten()
        .is_some()
    }
}

#[cfg(not(target_os = "android"))]
struct NoDocuments;

#[cfg(not(target_os = "android"))]
impl Documents for NoDocuments {
    async fn select(&self) -> Reply<Option<String>> {
        Err("document_unavailable")
    }
    async fn grant(&self, _: Grant, _: &str) -> bool {
        false
    }
}

// A late picker reply must not renew a grant removed by a concurrent source edit.
static WRITES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn pick(session: &Session, documents: &impl Documents) -> Reply<Option<String>> {
    if !session.platform().has_documents() {
        return Err("document_unavailable");
    }
    let revision = session
        .local(|core| core.catalog().catalog_sources())
        .await?
        .revision;
    let Some(key) = documents.select().await? else {
        return Ok(None);
    };
    let _write = WRITES.lock().await;
    let list = session
        .local(|core| core.catalog().catalog_sources())
        .await?;
    if list.revision != revision {
        return Err("sources_changed");
    }
    if list.sources.iter().flatten().any(|item| item == &key)
        && !documents.grant(Grant::Retain, &key).await
    {
        return Err("document_unavailable");
    }
    Ok(Some(key))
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

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn save_catalog_sources(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    session: SessionState<'_>,
    revision: u64,
    sources: Vec<String>,
    confirmed: bool,
) -> Reply<CatalogSources> {
    #[cfg(target_os = "android")]
    let (session, access) = (&*session, app);
    #[cfg(not(target_os = "android"))]
    let access = NoDocuments;
    save(session, &access, revision, sources, confirmed).await
}

async fn rollback(access: &impl Documents, retained: &[String]) {
    for key in retained {
        access.grant(Grant::Rollback, key).await;
    }
}

async fn save(
    session: &Session,
    access: &impl Documents,
    revision: u64,
    sources: Vec<String>,
    confirmed: bool,
) -> Reply<CatalogSources> {
    // Only a successful commit retires prior grants.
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
    if !added.is_empty() && !session.platform().has_documents() {
        return Err("document_unavailable");
    }
    for (index, key) in added.iter().enumerate() {
        // A timed-out Android invocation can still retain the grant. The native
        // grant queue processes its rollback after the original request.
        if !access.grant(Grant::Retain, key).await {
            rollback(access, &added[..=index]).await;
            return Err("document_unavailable");
        }
    }
    let saved = session
        .local(move |core| {
            core.catalog()
                .save_document_sources(revision, sources, confirmed)
        })
        .await;
    match &saved {
        Ok(value) if session.platform().has_documents() => {
            for key in documents(&previous) {
                if !value
                    .sources
                    .as_ref()
                    .is_some_and(|items| items.contains(&key))
                {
                    access.grant(Grant::Release, &key).await;
                }
            }
        }
        Ok(_) => {}
        Err(_) => rollback(access, &added).await,
    }
    saved
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::session::{snapshot, tests::sandbox, Refresh};
    use std::time::Duration;

    #[derive(Default)]
    struct Picker {
        reject: Option<String>,
        selection: Option<String>,
        hold: bool,
        started: tokio::sync::Notify,
        resume: tokio::sync::Notify,
        actions: std::sync::Mutex<Vec<(Grant, String)>>,
    }

    impl Documents for Picker {
        async fn select(&self) -> Reply<Option<String>> {
            if self.hold {
                self.started.notify_one();
                self.resume.notified().await;
            }
            Ok(self.selection.clone())
        }

        async fn grant(&self, action: Grant, key: &str) -> bool {
            self.actions.lock().unwrap().push((action, key.into()));
            action != Grant::Retain || self.reject.as_deref() != Some(key)
        }
    }

    #[tokio::test]
    async fn a_failed_retain_rolls_back_only_attempted_grants_including_the_uncertain_one() {
        let root = tempfile::tempdir().unwrap();
        let session = Session::default();
        session.open(sandbox(root.path()), || {}).await.unwrap();
        let rev = catalog_sources(&session).await.unwrap().revision;
        let [a, b, c] = [1, 2, 3].map(|n| format!("document:{n:064x}"));
        let picker = Picker {
            reject: Some(b.clone()),
            ..Default::default()
        };
        assert_eq!(
            save(&session, &picker, rev, vec![a.clone(), b.clone(), c], true)
                .await
                .err(),
            Some("document_unavailable")
        );
        assert_eq!(
            *picker.actions.lock().unwrap(),
            [
                (Grant::Retain, a.clone()),
                (Grant::Retain, b.clone()),
                (Grant::Rollback, a),
                (Grant::Rollback, b),
            ]
        );
        assert_eq!(catalog_sources(&session).await.unwrap().revision, rev);
        assert!(session.shutdown().await);
    }

    #[tokio::test]
    async fn remote_only_session_rejects_new_documents_and_preserves_saved_sources() {
        let root = tempfile::tempdir().unwrap();
        let session = Session {
            platform: super::super::Platform::Ios,
            ..Session::default()
        };
        session.open(sandbox(root.path()), || {}).await.unwrap();
        let rev = catalog_sources(&session).await.unwrap().revision;
        let url = "https://fixture.invalid/remote.json".to_string();
        let saved = save_catalog_sources(&session, rev, vec![url.clone()], true)
            .await
            .unwrap();
        let picker = Picker::default();
        assert_eq!(pick(&session, &picker).await, Err("document_unavailable"));
        let mixed = vec![url, format!("document:{:064x}", 1)];
        assert_eq!(
            save(&session, &picker, saved.revision, mixed, true)
                .await
                .unwrap_err(),
            "document_unavailable"
        );
        assert!(picker.actions.lock().unwrap().is_empty());
        let after = catalog_sources(&session).await.unwrap();
        assert_eq!(after.sources, saved.sources);
        assert_eq!(after.revision, saved.revision);
        assert!(session.shutdown().await);
    }

    #[tokio::test]
    async fn renews_only_current_grants_and_rolls_back_only_new_documents() {
        let root = tempfile::tempdir().unwrap();
        let session = Session::default();
        session.open(sandbox(root.path()), || {}).await.unwrap();
        let rev = catalog_sources(&session).await.unwrap().revision;
        let first = format!("document:{:064x}", 1);
        let second = format!("document:{:064x}", 2);
        let mut picker = Picker::default();
        assert_eq!(pick(&session, &picker).await.unwrap(), None);
        picker.selection = Some(first.clone());
        assert_eq!(pick(&session, &picker).await.unwrap(), picker.selection);
        assert!(picker.actions.lock().unwrap().is_empty());
        let saved = save(&session, &picker, rev, vec![first.clone()], true)
            .await
            .unwrap();
        assert_eq!(pick(&session, &picker).await.unwrap(), picker.selection);
        let bad = vec![first.clone(), second.clone(), "https://".into()];
        assert!(save(&session, &picker, saved.revision, bad, true)
            .await
            .is_err());
        assert_eq!(
            catalog_sources(&session).await.unwrap().sources,
            saved.sources
        );

        picker.hold = true;
        let changed = async {
            picker.started.notified().await;
            save(&session, &picker, saved.revision, vec![], false)
                .await
                .unwrap();
            picker.resume.notify_one();
        };
        let (late, ()) = tokio::join!(pick(&session, &picker), changed);
        assert_eq!(late, Err("sources_changed"));
        assert_eq!(
            *picker.actions.lock().unwrap(),
            [
                (Grant::Retain, first.clone()),
                (Grant::Retain, first.clone()),
                (Grant::Retain, second.clone()),
                (Grant::Rollback, second),
                (Grant::Release, first),
            ]
        );
        assert!(session.shutdown().await);
    }

    #[tokio::test]
    async fn saves_only_confirmed_sources_and_old_ack_does_not_clear_new_notification() {
        let root = tempfile::tempdir().unwrap();
        let session = Session::default();
        let core = session.open(sandbox(root.path()), || {}).await.unwrap();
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
