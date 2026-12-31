use super::settings::{effective_settings, ShellStartupSettings};
use crate::db::CustomAppEntry;
#[cfg(yezi_desktop)]
use crate::models::{DownloadTask, SharedUpdateItem, UpdateRule};
use crate::models::{HostQuotaEvent, WatchUpdatedPayload, WatchedApp};
use crate::oauth::OAuthUser;
use crate::AppState;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Local startup projection. An omitted field was unavailable, not authoritatively empty.
#[derive(Debug, Default, Serialize)]
pub struct StartupSnapshot {
    pub generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorites: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watched: Option<Vec<WatchedApp>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch_notifications: Option<Vec<WatchUpdatedPayload>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg(yezi_desktop)]
    pub update_rules: Option<Vec<UpdateRule>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_apps: Option<Vec<CustomAppEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg(yezi_desktop)]
    pub cached_updates: Option<Vec<SharedUpdateItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oauth_user: Option<Option<OAuthUser>>,
    pub oauth_refresh_needed: bool,
    #[cfg(yezi_desktop)]
    pub downloads: Vec<DownloadTask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_quotas: Option<Vec<HostQuotaEvent>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub startup_catalog_sync_token: Option<u64>,
}

/// The low bit represents a pending observation. A late acknowledgment cannot erase a newer one.
#[derive(Default)]
pub(crate) struct StartupCatalogSync(AtomicU64);

impl StartupCatalogSync {
    pub(crate) fn mark(&self) {
        let mut previous = self.0.load(Ordering::Acquire);
        loop {
            let token = (previous & !1).wrapping_add(2) | 1;
            match self
                .0
                .compare_exchange_weak(previous, token, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(actual) => previous = actual,
            }
        }
    }

    pub(crate) fn pending(&self) -> Option<u64> {
        let token = self.0.load(Ordering::Acquire);
        (token & 1 != 0).then_some(token)
    }

    pub(crate) fn acknowledge(&self, token: u64) -> bool {
        token & 1 != 0
            && self
                .0
                .compare_exchange(token, token & !1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }
}

pub(crate) fn read(
    state: &AppState,
    generation: u64,
    prepared: Option<&ShellStartupSettings>,
) -> StartupSnapshot {
    let local = state.db().ok().and_then(|db| {
        db.with_read_snapshot(|| {
            let settings = prepared
                .filter(|seed| {
                    seed.revision.is_some()
                        && seed
                            .database
                            .upgrade()
                            .is_some_and(|db| Arc::ptr_eq(&db, &state.db))
                        && db.read_revision().ok() == seed.revision
                })
                .map(|seed| seed.settings.clone())
                .or_else(|| effective_settings(db.get_all_settings().ok()?).ok());
            #[cfg(yezi_desktop)]
            let update_rules = db.get_all_rules().ok();
            #[cfg(yezi_desktop)]
            let cached_updates = update_rules.as_ref().and_then(|rules| {
                Some(super::updates_check::filter_cached_updates(
                    db.get_installed_apps().ok()?,
                    rules,
                    db.get_cached_updates().ok()?,
                ))
            });
            let (oauth_user, oauth_refresh_needed) =
                match crate::oauth::read_oauth_user_snapshot(&db) {
                    Ok((user, has_token)) => {
                        let refresh =
                            has_token && crate::oauth::should_refetch_oauth_user(user.as_ref());
                        let known = if user.is_none() && has_token {
                            None
                        } else {
                            Some(user)
                        };
                        (known, refresh)
                    }
                    Err(crate::AppError::Json(_)) => (
                        None,
                        db.get_setting(crate::oauth::SETTING_OAUTH_TOKEN)
                            .ok()
                            .flatten()
                            .is_some_and(|token| !token.trim().is_empty()),
                    ),
                    Err(_) => (None, false),
                };
            StartupSnapshot {
                settings,
                favorites: db.get_favorites().ok(),
                watched: db.get_watched_apps().ok(),
                watch_notifications: db.get_pending_watch_notifications().ok(),
                #[cfg(yezi_desktop)]
                update_rules,
                custom_apps: db.list_custom_apps(true).ok(),
                #[cfg(yezi_desktop)]
                cached_updates,
                oauth_user,
                oauth_refresh_needed,
                host_quotas: state.signals.quota_snapshot(|| db.list_host_quotas().ok()),
                ..Default::default()
            }
        })
        .ok()
    });
    StartupSnapshot {
        generation,
        #[cfg(yezi_desktop)]
        downloads: state.downloads.snapshot(),
        startup_catalog_sync_token: state.startup_catalog_synced.pending(),
        ..local.unwrap_or_else(|| StartupSnapshot {
            host_quotas: state.signals.quota_snapshot(|| None),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{BootstrapOptions, CoreRuntime};
    use serde_json::{json, Value};

    fn runtime(dir: &std::path::Path) -> Arc<CoreRuntime> {
        CoreRuntime::bootstrap(BootstrapOptions::isolated(dir)).unwrap()
    }

    #[tokio::test]
    async fn grouped_projection_is_local_tri_state_and_preserves_unaffected_fields() {
        let dir = tempfile::tempdir().unwrap();
        let core = runtime(dir.path());
        {
            let db = core.state.db().unwrap();
            db.set_setting("language", "en-US").unwrap();
            db.add_favorite("local/app", true).unwrap();
        }
        let first = core.startup_snapshot(None).await.unwrap();
        let generation = first.generation;
        let first = serde_json::to_value(first).unwrap();
        assert_eq!(
            first["settings"],
            json!(core.settings().get_settings().unwrap())
        );
        assert_eq!(first["favorites"], json!(["local/app"]));
        assert_eq!(first["oauth_user"], Value::Null);
        assert_eq!(first["oauth_refresh_needed"], false);
        #[cfg(not(yezi_desktop))]
        for key in ["update_rules", "cached_updates", "downloads"] {
            assert!(first.get(key).is_none(), "{key}");
        }
        for field in [
            "watched",
            "watch_notifications",
            #[cfg(yezi_desktop)]
            "update_rules",
            "custom_apps",
            #[cfg(yezi_desktop)]
            "cached_updates",
            #[cfg(yezi_desktop)]
            "downloads",
            "host_quotas",
        ] {
            assert_eq!(first[field], json!([]), "{field}");
        }
        {
            let db = core.state.db().unwrap();
            db.set_setting(crate::oauth::SETTING_OAUTH_TOKEN, "fixture-secret")
                .unwrap();
            db.set_setting(crate::oauth::SETTING_OAUTH_USER, "{malformed")
                .unwrap();
        }
        let damaged = core.startup_snapshot(None).await.unwrap();
        assert!(damaged.generation > generation);
        let damaged = serde_json::to_value(damaged).unwrap();
        assert!(damaged.get("oauth_user").is_none());
        assert_eq!(damaged["oauth_refresh_needed"], true);
        assert_eq!(damaged["favorites"], first["favorites"]);
        assert_eq!(damaged["settings"], first["settings"]);
        assert!(!damaged.to_string().contains("fixture-secret"));
        // Real SQLite read failure for the rules domain: dependent cached updates must not
        // become authoritative, and unrelated successful fields must still be delivered.
        rusqlite::Connection::open(core.paths.data_dir.join("yezi.db"))
            .unwrap()
            .execute_batch("ALTER TABLE update_rules RENAME TO broken_rule_fixture")
            .unwrap();
        let partial = serde_json::to_value(core.startup_snapshot(None).await.unwrap()).unwrap();
        assert!(partial.get("update_rules").is_none());
        assert!(partial.get("cached_updates").is_none());
        assert_eq!(partial["settings"], first["settings"]);
        assert_eq!(partial["favorites"], first["favorites"]);
    }

    #[tokio::test]
    async fn pre_window_settings_seed_is_reused_only_for_its_live_database_revision() {
        let dir = tempfile::tempdir().unwrap();
        let another_dir = tempfile::tempdir().unwrap();
        let core = runtime(dir.path());
        let another = runtime(another_dir.path());
        core.state
            .db()
            .unwrap()
            .set_setting("theme", "light")
            .unwrap();
        another
            .state
            .db()
            .unwrap()
            .set_setting("theme", "dark")
            .unwrap();
        let mut seed = core.settings().shell_startup_settings(&[]).unwrap();
        assert_eq!(seed.settings["theme"], "light");
        // A sentinel distinguishes consuming the existing prepared map from an accidental second SELECT.
        seed.settings.insert("theme".into(), "seed-read".into());
        let seed = Arc::new(seed);
        let snapshot = core
            .startup_snapshot(Some(Arc::clone(&seed)))
            .await
            .unwrap();
        assert_eq!(snapshot.settings.unwrap()["theme"], "seed-read");
        let independent = another
            .startup_snapshot(Some(Arc::clone(&seed)))
            .await
            .unwrap();
        assert_eq!(independent.settings.unwrap()["theme"], "dark");
        core.state
            .db()
            .unwrap()
            .set_setting("theme", "system")
            .unwrap();
        let after_edit = core.startup_snapshot(Some(seed)).await.unwrap();
        assert_eq!(after_edit.settings.unwrap()["theme"], "system");
    }

    #[tokio::test]
    async fn abandoned_or_late_snapshot_cannot_consume_the_catalog_notice() {
        let dir = tempfile::tempdir().unwrap();
        let core = runtime(dir.path());
        core.state.startup_catalog_synced.mark();
        let first = core
            .startup_snapshot(None)
            .await
            .unwrap()
            .startup_catalog_sync_token
            .unwrap();
        let retry = core
            .startup_snapshot(None)
            .await
            .unwrap()
            .startup_catalog_sync_token;
        assert_eq!(retry, Some(first), "reading is not acknowledgment");
        core.state.startup_catalog_synced.mark();
        let newest = core.startup_catalog_sync_token().unwrap();
        assert_ne!(first, newest);
        assert!(!core.acknowledge_startup_catalog_sync(first));
        assert_eq!(core.startup_catalog_sync_token(), Some(newest));
        assert!(core.acknowledge_startup_catalog_sync(newest));
        assert!(!core.acknowledge_startup_catalog_sync(newest));
        assert_eq!(core.startup_catalog_sync_token(), None);
    }
}
