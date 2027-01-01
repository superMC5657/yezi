use super::*;
use crate::config::CatalogConfig;
use crate::services::settings::{catalog_extras, save_setting_inner, CATALOG_SOURCES};
use crate::test_support::{serve, Reply};

fn item(repo: &str, name: &str) -> serde_json::Value {
    serde_json::json!({
        "id": format!("acme/{repo}"), "owner":"acme", "repo": repo, "name":name,
        "icon":"","icon_bg":"","description":"app","category":"dev","category_name":"Dev",
        "aliases":[],"default_version":"latest","license":"MIT","stars":1,"forks":0,
        "is_verified":true,"platforms":["windows"],"identifiers":{"windows":["app.exe"]}
    })
}

fn without_primary() -> CatalogConfig {
    CatalogConfig {
        default_source_url: String::new(),
        ..Default::default()
    }
}

fn restart(db: Database, config: &CatalogConfig) -> AppState {
    let catalog = CatalogService::new_empty();
    initialize_catalog(&catalog, &db, config).unwrap();
    AppState::test_with(db, catalog)
}

fn write_extras(db: &Database, sources: &[&str]) {
    db.set_setting(CATALOG_SOURCES, &serde_json::to_string(sources).unwrap())
        .unwrap();
}

#[test]
fn primary_status_exposes_no_address() {
    let official = crate::config::ProjectConfig::default().catalog;
    let custom = CatalogConfig {
        default_source_url: "https://private.example/catalog".into(),
        ..Default::default()
    };
    for (config, expected) in [
        (official, "official"),
        (custom, "custom"),
        (without_primary(), "disabled"),
    ] {
        let wire = serde_json::to_value(CatalogSources {
            revision: 1,
            primary: catalog_primary(&config),
            sources: Some(vec![]),
        })
        .unwrap();
        assert_eq!(
            wire,
            serde_json::json!({"revision": 1, "primary": expected, "sources": []})
        );
    }
}

#[tokio::test(start_paused = true)]
async fn stalled_sources_do_not_discard_completed_documents_or_change_priority() {
    let config = without_primary();
    let db = Database::open_in_memory().unwrap();
    let keys: Vec<_> = (1..=5).map(|n| format!("document:{n:064x}")).collect();
    write_extras(&db, &keys.iter().map(String::as_str).collect::<Vec<_>>());
    let state = restart(db, &config);
    let read = move |key: String| -> futures_util::future::BoxFuture<'static, Option<Vec<u8>>> {
        let index = keys.iter().position(|id| id == &key).unwrap() + 1;
        Box::pin(async move {
            if matches!(index, 1 | 3) {
                return std::future::pending().await;
            }
            if index == 2 {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let rows = [
                item("common", &format!("Source {index}")),
                item(&format!("r{index}"), "App"),
            ];
            Some(serde_json::to_vec(&rows).unwrap())
        })
    };
    let started = tokio::time::Instant::now();
    let revision = source_revision(&state.db().unwrap()).unwrap();
    let result = sync_sources(&state, true, &config, true, Some((revision, &read)))
        .await
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(result.updated && !result.all_failed);
    assert_eq!(result.count, 4);
    assert_eq!(
        state.catalog.get_catalog_item("acme/common").unwrap().name,
        "Source 2"
    );
    assert_eq!(
        serde_json::to_value(result.failures).unwrap(),
        serde_json::json!([{"index":1,"reason":"address"},{"index":3,"reason":"address"}])
    );
}

#[tokio::test]
async fn reconnect_queued_before_a_save_does_not_issue_a_duplicate_request() {
    let remote = serve(|_| Reply::ok(serde_json::json!([item("new", "New")]).to_string())).await;
    let config = without_primary();
    let state = restart(Database::open_in_memory().unwrap(), &config);
    let stale = source_revision(&state.db().unwrap()).unwrap();
    let read = |_: String| -> futures_util::future::BoxFuture<'static, Option<Vec<u8>>> {
        panic!("only the fixture server should be used")
    };
    let reconnect = sync_sources(&state, false, &config, false, Some((stale, &read)));
    let current = {
        let db = state.db().unwrap();
        write_extras(&db, &[&remote.base]);
        bump_revision(&db).unwrap();
        source_revision(&db).unwrap()
    };
    assert!(reconnect.await.is_err());
    assert_eq!(remote.hits(), 0);
    let result = sync_sources(&state, true, &config, false, Some((current, &read)))
        .await
        .unwrap();
    assert!(result.updated && !result.all_failed);
    assert_eq!(remote.hits(), 1);
}

#[tokio::test]
async fn offline_document_checks_preserve_an_existing_full_sync_cycle() {
    let remote =
        serve(|_| Reply::ok(serde_json::json!([item("remote", "Remote")]).to_string())).await;
    let config = CatalogConfig {
        default_source_url: remote.base.clone(),
        ..Default::default()
    };
    let db = Database::open_in_memory().unwrap();
    write_extras(&db, &[&format!("document:{}", "d".repeat(64))]);
    let state = restart(db, &config);
    let doc = |_: String| -> futures_util::future::BoxFuture<'static, Option<Vec<u8>>> {
        Box::pin(async { Some(serde_json::to_vec(&[item("doc", "Local")]).unwrap()) })
    };
    let revision = source_revision(&state.db().unwrap()).unwrap();
    let check = |force, local| sync_sources(&state, force, &config, local, Some((revision, &doc)));
    assert!(check(false, false).await.unwrap().updated);
    assert!(check(true, true).await.unwrap().updated);
    assert!(!check(false, false).await.unwrap().updated);
    assert_eq!(remote.hits(), 1);
    assert_eq!(state.catalog.get_catalog_count(), 2);
}

#[tokio::test]
async fn disable_primary_and_remove_every_extra_is_an_empty_catalog_not_a_reset() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("apps.db");
    let enabled = crate::config::ProjectConfig::default().catalog;
    let disabled = without_primary();
    let old = restart(Database::open(&path).unwrap(), &enabled);
    let old_id = old.catalog.get_catalog_items()[0].id.clone();
    assert!(old.catalog.get_catalog_count() > 0);
    let managed = serde_json::from_value(serde_json::json!({
        "app_id":old_id, "app_name":"managed", "version":"v1", "installed_at":1,
        "install_method":"portable", "install_path":"/app", "asset_name":"app.zip", "asset_sha256":""
    })).unwrap();
    let server =
        serve(|_| Reply::ok(serde_json::json!([item("extra", "Custom")]).to_string())).await;
    {
        let db = old.db().unwrap();
        db.add_favorite(&old_id, true).unwrap();
        db.save_installed_app(&managed).unwrap();
        write_extras(&db, &[&server.base]);
    }
    drop(old);
    let state = restart(Database::open(&path).unwrap(), &disabled);
    assert_eq!(state.catalog.get_catalog_count(), 0);
    assert_eq!(
        sync_with_config(&state, true, &disabled)
            .await
            .unwrap()
            .count,
        1
    );
    assert!(state.catalog.get_catalog_item(&old_id).is_none());
    assert_eq!(server.hits(), 1);
    write_extras(&state.db().unwrap(), &[]);
    drop(state);
    let state = restart(Database::open(&path).unwrap(), &disabled);
    for force in [false, true] {
        let result = sync_with_config(&state, force, &disabled).await.unwrap();
        assert_eq!(
            (result.count, result.failed_sources, result.updated),
            (0, 0, false)
        );
    }
    assert_eq!(server.hits(), 1);
    let db = state.db().unwrap();
    assert_eq!(db.get_favorites().unwrap(), std::slice::from_ref(&old_id));
    assert!(db.get_managed_record(&old_id).unwrap().is_some());
    assert_eq!(db.count_catalog_apps().unwrap(), 0);
    assert!(!db.get_favorite_entries().unwrap()[0].is_cataloged);
    drop(db);
    drop(state);
    let state = restart(Database::open(&path).unwrap(), &enabled);
    assert!(state.catalog.get_catalog_item(&old_id).is_some());
    assert!(state.catalog.get_catalog_item("acme/extra").is_none());
}

#[tokio::test]
async fn primary_and_extras_merge_in_order_with_source_specific_cache_and_failure_isolation() {
    let primary = serve(|req| {
        if req
            .to_ascii_lowercase()
            .contains("if-none-match: \"primary\"")
        {
            return Reply::status("304 Not Modified");
        }
        Reply::ok(serde_json::json!([item("same", "Primary")]).to_string())
            .header("ETag", "\"primary\"")
    })
    .await;
    let extra = serve(|req| {
        if req.to_ascii_lowercase().contains("if-none-match: \"one\"") {
            return Reply::status("304 Not Modified");
        }
        Reply::ok(serde_json::json!([item("same", "Extra"), item("one", "One")]).to_string())
            .header("ETag", "\"one\"")
    })
    .await;
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("db");
    let local = tmp.path().join("local.json");
    let local_url = local.to_str().unwrap();
    std::fs::write(
        &local,
        serde_json::json!([item("two", "Two"), item("one", "Shadow")]).to_string(),
    )
    .unwrap();
    let config = CatalogConfig {
        default_source_url: primary.base.clone(),
        ..Default::default()
    };
    let db = Database::open(&db_path).unwrap();
    write_extras(&db, &[&extra.base, local_url]);
    let state = restart(db, &config);
    let result = sync_with_config(&state, false, &config).await.unwrap();
    assert_eq!(
        (result.count, result.failed_sources, result.updated),
        (3, 0, true)
    );
    assert_eq!(
        state.catalog.get_catalog_item("acme/same").unwrap().name,
        "Primary"
    );
    assert_eq!(
        state.catalog.get_catalog_item("acme/one").unwrap().name,
        "One"
    );
    assert!(
        !state
            .catalog
            .get_catalog_item("acme/two")
            .unwrap()
            .is_verified
    );
    assert!(state.catalog.get_trusted_catalog_items().is_empty());
    assert!(state.catalog.get_trusted_catalog_item("acme/one").is_none());
    assert!(state
        .catalog
        .get_trusted_catalog_item("acme/same")
        .is_none());
    assert!(
        !sync_with_config(&state, false, &config)
            .await
            .unwrap()
            .updated
    );
    assert_eq!(primary.hits(), 1);
    assert_eq!(extra.hits(), 1);
    drop(state);

    let state = restart(Database::open(&db_path).unwrap(), &config);
    assert_eq!(state.catalog.get_catalog_count(), 3);
    clear_catalog_sync_cycle(&state.db().unwrap()).unwrap();
    std::fs::write(&local, "{invalid").unwrap();
    let partial = sync_with_config(&state, false, &config).await.unwrap();
    assert_eq!(
        (partial.failed_sources, partial.updated, partial.count),
        (1, false, 3)
    );
    assert_eq!(partial.failures[0].index, 2);
    assert!(matches!(
        partial.failures[0].reason,
        CatalogSourceFailureReason::Manifest
    ));
    assert_eq!(primary.hits(), 2);
    assert_eq!(extra.hits(), 2);
    assert!(primary.requests()[1]
        .to_ascii_lowercase()
        .contains("if-none-match: \"primary\""));
    assert!(extra.requests()[1]
        .to_ascii_lowercase()
        .contains("if-none-match: \"one\""));
    assert!(extra
        .requests()
        .iter()
        .all(|req| !req.to_ascii_lowercase().contains("authorization:")));
    assert!(state.catalog.get_catalog_item("acme/two").is_some());

    std::fs::write(
        &local,
        serde_json::json!([item("three", "Three")]).to_string(),
    )
    .unwrap();
    let retried = sync_with_config(&state, false, &config).await.unwrap();
    assert_eq!(
        (retried.failed_sources, retried.updated, retried.count),
        (0, true, 3)
    );
    assert!(state.catalog.get_catalog_item("acme/two").is_none());
    assert!(state.catalog.get_catalog_item("acme/three").is_some());
    write_extras(&state.db().unwrap(), &[local_url]);
    drop(state);
    let state = restart(Database::open(&db_path).unwrap(), &without_primary());
    assert_eq!(state.catalog.get_catalog_count(), 1);
    assert!(state.catalog.get_catalog_item("acme/three").is_some());
    std::fs::write(&local, "invalid").unwrap();
    assert!(
        sync_with_config(&state, true, &without_primary())
            .await
            .unwrap()
            .all_failed
    );
    assert!(state.catalog.get_catalog_item("acme/three").is_some());
}

#[tokio::test]
async fn removed_while_fetching_discards_late_results_even_after_readding() {
    let state = std::sync::Arc::new(AppState::test_with(
        Database::open_in_memory().unwrap(),
        CatalogService::new_empty(),
    ));
    let changing = state.clone();
    let server = serve(move |_| {
        let extras = catalog_extras(&changing.db().unwrap()).unwrap();
        save_setting_inner(&changing, CATALOG_SOURCES, "[]").unwrap();
        save_setting_inner(
            &changing,
            CATALOG_SOURCES,
            &serde_json::to_string(&extras).unwrap(),
        )
        .unwrap();
        Reply::ok(serde_json::json!([item("stale", "Late")]).to_string())
    })
    .await;
    write_extras(&state.db().unwrap(), &[&server.base]);
    let error = sync_with_config(&state, true, &without_primary())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("已更改"));
    assert_eq!(server.hits(), 1);
    assert!(state.catalog.get_catalog_item("acme/stale").is_none());
}

#[tokio::test]
async fn upgrade_retries_full_sync_until_success_then_skips_the_same_day() {
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let server = serve(move |req| {
        assert!(!req.to_lowercase().contains("if-none-match:"));
        if calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 1 {
            return Reply::status("400 Bad Request");
        }
        Reply::ok(serde_json::json!([item("app", "App")]).to_string()).header("ETag", "\"ok\"")
    })
    .await;
    let db = Database::open_in_memory().unwrap();
    write_extras(&db, &[&server.base]);
    let config = without_primary();
    let state = restart(db, &config);
    let sync = || sync_with_config(&state, false, &config);
    assert!(sync().await.unwrap().updated);
    state
        .db()
        .unwrap()
        .set_setting(LAST_SYNCED_VERSION, "0.0.1")
        .unwrap();
    assert!(sync().await.unwrap().all_failed);
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_setting(LAST_SYNCED_VERSION)
            .unwrap()
            .as_deref(),
        Some("0.0.1")
    );
    assert!(sync().await.unwrap().updated);
    assert!(!sync().await.unwrap().updated);
    assert_eq!(server.hits(), 3);
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_setting(LAST_SYNCED_VERSION)
            .unwrap()
            .as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

#[tokio::test]
async fn corrupt_snapshot_forces_unconditional_request_then_repairs_validator() {
    let server = serve(|req| {
        if req.to_ascii_lowercase().contains("if-none-match:") {
            return Reply::status("304 Not Modified");
        }
        Reply::ok(serde_json::json!([item("tool", "Tool")]).to_string()).header("ETag", "\"v1\"")
    })
    .await;
    let db = Database::open_in_memory().unwrap();
    write_extras(&db, &[&server.base]);
    let config = without_primary();
    let state = restart(db, &config);
    assert!(
        sync_with_config(&state, false, &config)
            .await
            .unwrap()
            .updated
    );
    {
        let db = state.db().unwrap();
        clear_catalog_sync_cycle(&db).unwrap();
        assert_eq!(
            state
                .catalog
                .cached_manifest_etag(&db, &server.base)
                .unwrap()
                .as_deref(),
            Some("\"v1\"")
        );
        db.exec_write(
            "UPDATE catalog_source_snapshots SET items_json='{' WHERE url=?1",
            [&server.base],
        )
        .unwrap();
    }
    assert!(
        sync_with_config(&state, false, &config)
            .await
            .unwrap()
            .updated
    );
    clear_catalog_sync_cycle(&state.db().unwrap()).unwrap();
    let not_modified = sync_with_config(&state, false, &config).await.unwrap();
    assert!(!not_modified.updated);
    assert_eq!(not_modified.failed_sources, 0);
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert!(!requests[0].to_ascii_lowercase().contains("if-none-match:"));
    assert!(!requests[1].to_ascii_lowercase().contains("if-none-match:"));
    assert!(requests[2]
        .to_ascii_lowercase()
        .contains("if-none-match: \"v1\""));
}

#[tokio::test]
async fn unsolicited_304_is_not_success_without_a_snapshot() {
    let server = serve(|_| Reply::status("304 Not Modified")).await;
    let db = Database::open_in_memory().unwrap();
    write_extras(&db, &[&server.base]);
    let state = restart(db, &without_primary());
    assert!(
        sync_with_config(&state, false, &without_primary())
            .await
            .unwrap()
            .all_failed
    );
    assert_eq!(state.catalog.get_catalog_count(), 0);
}

#[tokio::test]
async fn second_database_connection_cannot_reactivate_a_removed_feed() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("shared.db");
    let db = Database::open(&path).unwrap();
    let second_path = path.clone();
    let server = serve(move |_| {
        let other = Database::open(&second_path).unwrap();
        other
            .with_immediate_transaction(|| {
                write_extras(&other, &[]);
                let catalog = CatalogService::new_empty();
                catalog.reconcile_sources(&other, None, &[], &[])?;
                clear_catalog_sync_cycle(&other)
            })
            .unwrap();
        Reply::ok(serde_json::json!([item("stale", "Obsolete")]).to_string())
    })
    .await;
    write_extras(&db, &[&server.base]);
    let state = restart(db, &without_primary());
    // 模拟另一个连接直接改来源却未更新版本；提交仍须复核列表本身。
    assert!(sync_with_config(&state, true, &without_primary())
        .await
        .unwrap_err()
        .to_string()
        .contains("已更改"));
    let db = Database::open(&path).unwrap();
    assert_eq!(server.hits(), 1);
    assert!(catalog_extras(&db).unwrap().is_empty());
    assert!(db.catalog_snapshot_urls().unwrap().is_empty());
    assert_eq!(db.count_catalog_apps().unwrap(), 0);
    assert_eq!(state.catalog.get_catalog_count(), 0);
    assert!(db
        .get_setting(SETTING_CATALOG_LAST_SYNCED_URL)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn damaged_extra_list_is_paused_recoverable_and_not_exported_as_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("private.db");
    let broken = r#"["missing"#;
    let db = Database::open(&path).unwrap();
    db.set_setting(CATALOG_SOURCES, broken).unwrap();
    db.add_favorite("acme/mine", false).unwrap();
    let state = restart(db, &without_primary());
    let settings = super::super::settings::get_settings(&state).unwrap();
    assert_eq!(settings[CATALOG_SOURCES], "null");
    assert!(!settings.contains_key("catalog_source_urls_recovery"));
    let report = sync_with_config(&state, true, &without_primary())
        .await
        .unwrap();
    assert!(!report.updated);
    assert_eq!(report.count, 0);
    {
        let db = state.db().unwrap();
        assert_eq!(
            db.get_setting(CATALOG_SOURCES).unwrap().as_deref(),
            Some(broken)
        );
        #[cfg(yezi_desktop)]
        assert!(crate::userdata::build_user_data_backup(&db).is_err());
    }
    drop(state);
    let state = restart(
        Database::open(&path).unwrap(),
        &crate::config::get_project_config().catalog,
    );
    save_setting_inner(&state, CATALOG_SOURCES, "[]").unwrap();
    drop(state);
    let db = Database::open(path).unwrap();
    assert_eq!(
        db.get_setting(CATALOG_SOURCES).unwrap().as_deref(),
        Some("[]")
    );
    assert_eq!(
        db.get_setting("catalog_source_urls_recovery")
            .unwrap()
            .as_deref(),
        Some(broken)
    );
    assert_eq!(db.get_favorites().unwrap(), ["acme/mine"]);
    #[cfg(yezi_desktop)]
    assert!(!crate::userdata::build_user_data_backup(&db)
        .unwrap()
        .contains("missing"));
}

#[tokio::test]
async fn failures_identify_the_source_not_its_url_and_leave_other_sources_available() {
    let ok = serve(|_| Reply::ok(serde_json::json!([item("ok", "Good")]).to_string())).await;
    let target = ok.base.clone();
    let redirected =
        serve(move |_| Reply::status("302 Found").header("Location", target.clone())).await;
    let blocked = serve(|_| {
        let mut row = item("closed", "Closed");
        row["license"] = "unknown".into();
        Reply::ok(serde_json::json!([row, item("other", "Not merged")]).to_string())
    })
    .await;
    let db = Database::open_in_memory().unwrap();
    write_extras(&db, &[&ok.base, &blocked.base]);
    let config = CatalogConfig {
        default_source_url: format!("{}/test.json?version=private-value", redirected.base),
        ..Default::default()
    };
    let state = restart(db, &config);
    let report = sync_with_config(&state, true, &config).await.unwrap();
    assert_eq!(
        (report.failed_sources, report.all_failed, report.count),
        (2, false, 1)
    );
    assert_eq!(ok.hits(), 1, "must not follow the unsolicited redirect");
    assert_eq!(
        serde_json::to_value(&report.failures).unwrap(),
        serde_json::json!([
            {"index": 0, "reason": "address"}, {"index": 2, "reason": "license"}
        ])
    );
    assert!(!serde_json::to_string(&report)
        .unwrap()
        .contains("private-value"));
    assert!(state.catalog.get_catalog_item("acme/ok").is_some());
    assert!(state.catalog.get_catalog_item("acme/other").is_none());
}

#[tokio::test]
async fn disabling_primary_in_another_instance_rejects_late_and_future_fetches() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("shared.db");
    let db = Database::open(&path).unwrap();
    db.add_favorite("acme/mine", false).unwrap();
    let second_path = path.clone();
    let server = serve(move |_| {
        let other = restart(Database::open(&second_path).unwrap(), &without_primary());
        assert_eq!(other.catalog.get_catalog_count(), 0);
        Reply::ok(serde_json::json!([item("stale", "Obsolete")]).to_string())
    })
    .await;
    let config = CatalogConfig {
        default_source_url: server.base.clone(),
        ..Default::default()
    };
    let old = restart(db, &config);
    let revision = source_revision(&old.db().unwrap()).unwrap();
    let same = restart(Database::open(&path).unwrap(), &config);
    assert_eq!(source_revision(&same.db().unwrap()).unwrap(), revision);
    let err = sync_with_config(&old, true, &config).await.unwrap_err();
    assert!(err.to_string().contains("已更改"));
    assert!(sync_with_config(&same, true, &config).await.is_err());
    assert!(save_setting_inner(&old, CATALOG_SOURCES, "[]").is_err());
    assert_eq!(server.hits(), 1);
    let db = Database::open(path).unwrap();
    assert!(source_revision(&db).unwrap() > revision);
    assert!(db.get_setting(CATALOG_SOURCES).unwrap().is_none());
    assert!(db.catalog_snapshot_urls().unwrap().is_empty());
    assert_eq!(db.get_favorites().unwrap(), ["acme/mine"]);
    assert_eq!(db.count_catalog_apps().unwrap(), 0);
    assert_eq!(old.catalog.get_catalog_count(), 0);
}

#[tokio::test]
async fn concurrent_forced_syncs_share_one_upstream_wave_but_not_the_next_refresh() {
    use std::sync::Arc;
    use tokio::sync::Notify;
    let entered = Arc::new(Notify::new());
    let gate = Arc::new(Notify::new());
    let server = yezi_net::test_support::serve_concurrent({
        let entered = entered.clone();
        let gate = gate.clone();
        move |_| {
            let entered = entered.clone();
            let gate = gate.clone();
            async move {
                entered.notify_one();
                gate.notified().await;
                Reply::ok(serde_json::json!([item("shared", "Shared")]).to_string())
            }
        }
    })
    .await;
    let config = CatalogConfig {
        default_source_url: server.base.clone(),
        ..Default::default()
    };
    let state = restart(Database::open_in_memory().unwrap(), &config);
    let wave =
        futures_util::future::join_all((0..5).map(|_| sync_with_config(&state, true, &config)));
    let finish = async {
        entered.notified().await;
        gate.notify_one();
    };
    let (results, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(wave, finish)
    })
    .await
    .expect("same force refreshes must not queue duplicate upstream fetches");
    assert!(results.into_iter().all(|r| {
        let r = r.unwrap();
        r.updated && r.count == 1 && !r.all_failed
    }));
    assert_eq!(server.hits(), 1);
    let (second, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(sync_with_config(&state, true, &config), async {
            entered.notified().await;
            gate.notify_one();
        })
    })
    .await
    .unwrap();
    assert!(second.unwrap().updated);
    assert_eq!(server.hits(), 2);
}

#[tokio::test]
async fn document_grants_share_validation_cache_rollback_and_offline_projection() {
    let state = std::sync::Arc::new(AppState::test_with(
        Database::open_in_memory().unwrap(),
        CatalogService::new_empty(),
    ));
    let api = super::super::CatalogFacade {
        state: state.clone(),
    };
    {
        let db = state.db().unwrap();
        let mut raw = item("overlay", "Local");
        raw["homepage"] = "https://example.org".into();
        let overlay = serde_json::from_value(raw).unwrap();
        db.upsert_custom_app_payload(&overlay).unwrap();
        db.mark_custom_app_collected("acme/overlay").unwrap();
    }
    let key = format!("document:{}", "c".repeat(64));
    let selected = vec![key.clone(), "https://fixture.invalid/catalog.json".into()];
    for bad in [
        vec!["content://private/document/one".to_string()],
        vec!["file:///etc/private".to_string()],
        vec!["private.json".to_string()],
        vec!["document:forged".to_string()],
        vec![key.clone(), key.clone()],
        vec!["http://a:b@test.invalid".to_string()],
        vec![
            "https://A.test".to_string(),
            "https://a.test:443/#fragment".to_string(),
        ],
        vec![
            crate::config::ProjectConfig::default()
                .catalog
                .default_source_url,
        ],
    ] {
        assert!(api.save_document_sources(0, bad, true).is_err());
    }
    assert!(api
        .save_document_sources(0, selected.clone(), false)
        .is_err());
    let saved = api
        .save_document_sources(0, selected.clone(), true)
        .unwrap();
    assert_eq!(saved.sources, Some(selected.clone()));
    assert!(api.save_document_sources(0, vec![], true).is_err());
    let reader = move |body: Option<Vec<u8>>| {
        let key = key.clone();
        move |id: String| -> futures_util::future::BoxFuture<'static, Option<Vec<u8>>> {
            assert_eq!(id, key);
            Box::pin(std::future::ready(body.clone()))
        }
    };
    let good = serde_json::to_vec(&[item("sample", "Sample")]).unwrap();
    let result = api
        .sync_with_documents(saved.revision, true, true, &reader(Some(good)))
        .await
        .unwrap();
    assert!(result.updated && result.failed_sources == 0);
    assert!(
        !state
            .catalog
            .get_catalog_item("acme/sample")
            .unwrap()
            .is_verified
    );
    assert!(state
        .db()
        .unwrap()
        .get_setting(SETTING_CATALOG_LAST_SYNCED_DAY)
        .unwrap()
        .is_none());
    let mut closed = item("closed", "Closed");
    closed["license"] = "proprietary".into();
    for (bytes, reason) in [
        (None, "address"),
        (Some(b"broken".to_vec()), "manifest"),
        (Some(serde_json::to_vec(&[closed]).unwrap()), "license"),
    ] {
        let report = api
            .sync_with_documents(saved.revision, true, true, &reader(bytes))
            .await
            .unwrap();
        assert!(report.all_failed);
        assert_eq!(
            serde_json::to_value(report.failures).unwrap(),
            serde_json::json!([{"index":1,"reason":reason}])
        );
        assert!(state.catalog.get_catalog_item("acme/sample").is_some());
        assert!(state.catalog.get_catalog_item("acme/overlay").is_some());
    }
    state
        .db()
        .unwrap()
        .exec_write(
            "CREATE TRIGGER deny_projection BEFORE DELETE ON catalog_apps
         BEGIN SELECT RAISE(ABORT, 'test'); END",
            [],
        )
        .unwrap();
    assert!(api
        .sync_with_documents(saved.revision, true, true, &reader(Some(b"[]".to_vec())))
        .await
        .is_err());
    assert!(state.catalog.get_catalog_item("acme/sample").is_some());
    assert!(api
        .save_document_sources(saved.revision, vec![], false)
        .is_err());
    assert_eq!(api.catalog_sources().unwrap().sources, Some(selected));
    assert!(state.catalog.get_catalog_item("acme/overlay").is_some());
    state
        .db()
        .unwrap()
        .exec_write("DROP TRIGGER deny_projection", [])
        .unwrap();
    api.save_document_sources(saved.revision, vec![], false)
        .unwrap();
    assert!(state.catalog.get_catalog_item("acme/sample").is_none());
    assert!(state.catalog.get_catalog_item("acme/overlay").is_some());
}
