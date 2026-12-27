use super::{inventory_tests::inventory_fixture, *};
use crate::test_support::{serve_concurrent, Reply};
use serde_json::{json, Value};

fn sources(base: &str) -> DetailSources<'_> {
    DetailSources {
        github_api_base: Some(base),
        forge: None,
    }
}

fn releases(request: &str) -> Value {
    assert!(request.starts_with("POST /graphql "));
    assert!(request
        .to_lowercase()
        .contains("authorization: bearer fixture"));
    let body: Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
    let mut data = json!({});
    for (key, repo) in body["variables"].as_object().unwrap() {
        if let Some(idx) = key.strip_prefix('n') {
            let published = if repo == "old" {
                "2000-01-01T00:00:00Z"
            } else {
                "2099-01-01T00:00:00Z"
            };
            data[format!("r{idx}")] = json!({"latestRelease":{
                "tagName":"v3.0.0", "publishedAt":published, "description":repo
            }});
        }
    }
    json!({"data":data})
}

#[tokio::test]
async fn failed_request_for_replaced_installation_does_not_count_against_current_install() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, mut app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    let srv = serve_concurrent(|_| async { Reply::status("429 Too Many Requests") }).await;
    let (result, ()) = tokio::join!(biased;
        check_for_updates_inner(state, true, sources(&srv.base)),
        async {
            app.version = "3.0.0".into();
            state.db().unwrap().save_installed_app(&app).unwrap();
        }
    );
    assert!(srv.hits() > 0);
    let report = result.unwrap();
    assert_eq!(report.unconfirmed, 0);
    assert!(report.items.is_empty());
}

#[tokio::test]
async fn manual_inventory_batches_and_offline_checks_read_only_confirmed_rows() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let endpoint = crate::github::github_latest_release_endpoint("acme", "widget");
    {
        let db = state.db().unwrap();
        db.save_etag(&endpoint, "original", r#"{"tag_name":"1","assets":[]}"#, 1)
            .unwrap();
        for i in 0..51 {
            let mut other = app.clone();
            other.app_id = format!("acme/app{i}");
            db.save_installed_app(&other).unwrap();
        }
        db.set_frozen_status("acme/app50", true).unwrap();
        db.set_skip_version("acme/app49", Some("3.0.0")).unwrap();
    }
    let srv = serve_concurrent(|raw| async move { Reply::ok(releases(&raw).to_string()) }).await;
    let run = |force| check_for_updates_inner(state, force, sources(&srv.base));
    assert_eq!(run(false).await.unwrap().items.len(), 1);
    assert_eq!(srv.hits(), 0);
    let mut stream = crate::event_stream::CoreEventStream::new(rt.clone());
    let items = run(true).await.unwrap().items;
    assert_eq!(items.len(), 50);
    let mut checked = 0;
    let mut found = HashMap::new();
    let mut finished = None;
    while let Some(frame) = stream.try_event() {
        match frame.event {
            CoreEvent::UpdateCheckProgress(progress) => {
                assert!(finished.is_none());
                assert_eq!((progress.checked, progress.total), (checked, 51));
                checked += 1;
            }
            CoreEvent::UpdateItemFound(item) => {
                assert!(finished.is_none());
                assert!(found.insert(item.app_id.clone(), item).is_none());
            }
            CoreEvent::UpdateCheckFinished(done) => assert!(finished.replace(done).is_none()),
            _ => {}
        }
    }
    assert_eq!(checked, 52);
    assert_eq!(
        finished,
        Some(UpdateCheckFinished {
            total_checked: 51,
            total_found: items.len()
        })
    );
    assert_eq!(found.len(), items.len());
    for item in items {
        let live = &found[&item.app_id];
        assert!(Arc::ptr_eq(live, &item));
        assert_eq!(item.latest_version, "v3.0.0");
        assert_eq!(item.changelog, item.app_id.split_once('/').unwrap().1);
    }
    let requests = srv.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].matches(":repository(").count(), 50);
    assert_eq!(requests[1].matches(":repository(").count(), 1);
    assert!(requests.iter().all(|r| r.contains("description")
        && r.contains("releaseAssets(first:100)")
        && !r.contains("app50")));
    assert_eq!(run(false).await.unwrap().items.len(), 50);
    assert_eq!(srv.hits(), 2);
    assert_eq!(
        state.db().unwrap().get_etag(&endpoint).unwrap().as_deref(),
        Some("original")
    );
}

#[tokio::test]
async fn manual_watch_batches_only_eligible_apps_and_honors_recent_release_window() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    {
        let db = state.db().unwrap();
        for name in ["old", "new", "hidden", "frozen"] {
            db.watch_app(&format!("acme/{name}"), false).unwrap();
        }
        db.set_hidden_status("acme/hidden", true).unwrap();
        db.set_frozen_status("acme/frozen", true).unwrap();
    }
    let srv = serve_concurrent(|raw| async move { Reply::ok(releases(&raw).to_string()) }).await;
    let run = |force| check_watched_updates_inner(state, force, sources(&srv.base));
    assert!(run(false).await.unwrap().items.is_empty());
    assert_eq!(srv.hits(), 0);
    let pending = run(true).await.unwrap().items;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].app_id, "acme/new");
    assert_eq!(srv.hits(), 1);
    let raw = &srv.requests()[0];
    assert_eq!(raw.matches(":repository(").count(), 2);
    assert!(
        raw.contains("publishedAt")
            && !raw.contains("description")
            && !raw.contains("releaseAssets")
    );
    let watched = state.db().unwrap().get_watched_apps().unwrap();
    for w in watched {
        assert_eq!(
            w.last_notified_version.is_some(),
            matches!(w.app_id.as_str(), "acme/old" | "acme/new")
        );
    }
}

#[tokio::test]
async fn anonymous_manual_checks_share_rest_validator_and_automatic_checks_stay_offline() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    state.db().unwrap().watch_app(&app.app_id, false).unwrap();
    let srv = serve_concurrent(|raw| async move {
        assert!(raw.starts_with("GET /repos/acme/widget/releases/latest "));
        if raw.to_lowercase().contains("if-none-match: \"valid\"") {
            Reply::status("304 Not Modified")
        } else {
            Reply::ok(r#"{"tag_name":"v3.0.0","body":"notes","assets":[],"published_at":"2099-01-01T00:00:00Z"}"#).header("ETag","\"valid\"")
        }
    }).await;
    let src = sources(&srv.base);
    check_for_updates_inner(state, false, src).await.unwrap();
    check_watched_updates_inner(state, false, src)
        .await
        .unwrap();
    assert_eq!(srv.hits(), 0);
    assert_eq!(
        check_for_updates_inner(state, true, src)
            .await
            .unwrap()
            .items[0]
            .changelog,
        "notes"
    );
    assert_eq!(
        check_watched_updates_inner(state, true, src)
            .await
            .unwrap()
            .items[0]
            .version,
        "v3.0.0"
    );
    assert_eq!(
        check_for_updates_inner(state, true, src)
            .await
            .unwrap()
            .items[0]
            .latest_version,
        "v3.0.0"
    );
    assert_eq!(srv.hits(), 3);
    for raw in &srv.requests()[1..] {
        assert!(raw.to_lowercase().contains("if-none-match: \"valid\""));
    }
}

#[tokio::test]
async fn partial_errors_and_late_credentials_never_replace_authoritative_checks() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, mut app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    app.app_id = "acme/ok".into();
    state.db().unwrap().save_installed_app(&app).unwrap();
    let srv = serve_concurrent(|raw| async move {
        let mut result = releases(&raw);
        let alias = if result["data"]["r0"]["latestRelease"]["description"] == "widget" {
            "r0"
        } else {
            "r1"
        };
        result["errors"] = json!([{"path":[alias,"latestRelease"]}]);
        Reply::ok(result.to_string())
    })
    .await;
    let report = check_for_updates_inner(state, true, sources(&srv.base))
        .await
        .unwrap();
    assert_eq!(report.unconfirmed, 1);
    assert!(!report.rate_limited);
    let items = report.items;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].app_id, "acme/ok");
    assert_eq!(items[1].app_id, "acme/widget");
    assert_eq!(items[1].changelog, "known");
    assert_eq!(srv.hits(), 1);
    let late = serve_concurrent(|raw| async move { Reply::ok(releases(&raw).to_string()) }).await;
    let (out, _) = tokio::join!(biased;
        check_for_updates_inner(state,true,sources(&late.base)),
        async { *state.github_token.lock().unwrap() = None; }
    );
    assert!(out.is_err());
    assert_eq!(late.hits(), 1);
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_cached_update_version("acme/widget")
            .unwrap()
            .unwrap()
            .1,
        "known"
    );
}

#[tokio::test]
async fn watch_limit_stops_later_batches_and_unwatch_discards_delayed_release() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    state.db().unwrap().watch_app(&app.app_id, false).unwrap();
    let late = serve_concurrent(|raw| async move { Reply::ok(releases(&raw).to_string()) }).await;
    let (out, _) = tokio::join!(biased;
        check_watched_updates_inner(state,true,sources(&late.base)),
        async { state.db().unwrap().unwatch_app(&app.app_id).unwrap(); }
    );
    assert!(out.unwrap().items.is_empty());
    assert_eq!(late.hits(), 1);
    for i in 0..51 {
        state
            .db()
            .unwrap()
            .watch_app(&format!("acme/a{i}"), false)
            .unwrap();
    }
    let srv = serve_concurrent(|_| async { Reply::status("429 Too Many Requests") }).await;
    assert!(check_watched_updates_inner(state, true, sources(&srv.base))
        .await
        .is_err());
    assert_eq!(srv.hits(), 1);
    assert!(state
        .db()
        .unwrap()
        .get_watched_apps()
        .unwrap()
        .iter()
        .all(|w| w.last_notified_version.is_none()));
}

#[tokio::test]
async fn rebuild_comparison_uses_installed_name_alongside_full_candidate_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, mut app, _) = inventory_fixture(dir.path(), dir.path(), "deb");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let srv = serve_concurrent(|raw| async move {
        let mut body = releases(&raw);
        let data: Value = serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
        let query = data["query"].as_str().unwrap();
        assert!(!query.contains("widget"));
        assert!(query.contains("releaseAssets(first:100)") && query.contains("id name digest"));
        assert!(!raw.contains("widget.deb"));
        body["data"]["r0"]["latestRelease"]["releaseAssets"] = json!({
            "pageInfo":{"hasNextPage":false},
            "nodes":[{"name":"widget.deb","digest":format!("sha256:{}", "A".repeat(64))}]
        });
        Reply::ok(body.to_string())
    })
    .await;
    let mut batch = UpdateBatch::new(state, true, UpdateKind::Installed).unwrap();
    let rows = batch
        .fetch(
            state,
            Some(&srv.base),
            &[
                UpdateTarget {
                    id: &app.app_id,
                    asset: Some("widget.deb"),
                },
                UpdateTarget {
                    id: "gitlab:acme/widget",
                    asset: None,
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[&app.app_id].asset_digests["widget.deb"],
        "a".repeat(64)
    );
    assert_eq!(srv.hits(), 1);

    app.asset_name = "widget.deb".into();
    app.version = "3.0.0".into();
    app.asset_sha256 = "b".repeat(64);
    {
        let db = state.db().unwrap();
        db.save_installed_app(&app).unwrap();
        db.exec_write("INSERT INTO receipt_bindings SELECT app_id,installation_id,generation FROM installation_instances WHERE app_id=?1",[&app.app_id]).unwrap();
        let snapshot = json!({"release":"v3.0.0","asset":app.asset_name,"digest":app.asset_sha256,"archive_observed":true});
        db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status)
                      SELECT 'check-deb',app_id,installation_id,generation,'deb_install',?2,'deb_done'
                      FROM installation_instances WHERE app_id=?1", [&app.app_id,&snapshot.to_string()]).unwrap();
    }
    let run = |force| check_for_updates_inner(state, force, sources(&srv.base));
    assert_eq!(run(true).await.unwrap().items.len(), 1);
    for (nodes, expected) in [
        (json!([{"name":"widget.deb","digest":null}]), 1),
        (json!([]), 0),
    ] {
        let server = serve_concurrent(move |raw| {
            let nodes = nodes.clone();
            async move {
                let mut body = releases(&raw);
                body["data"]["r0"]["latestRelease"]["releaseAssets"] =
                    json!({"nodes":nodes,"pageInfo":{"hasNextPage":false}});
                Reply::ok(body.to_string())
            }
        })
        .await;
        let result = check_for_updates_inner(state, true, sources(&server.base))
            .await
            .unwrap();
        assert_eq!(result.items.len(), expected);
        assert_eq!(result.unconfirmed, 0);
        assert_eq!(run(false).await.unwrap().items.len(), expected);
        assert_eq!(rt.updates().get_cached_updates().unwrap().len(), expected);
        let evidence = state
            .db()
            .unwrap()
            .release_evidence(&app.app_id)
            .unwrap()
            .unwrap();
        assert_eq!(evidence.digests.len(), expected);
        assert_eq!(evidence.missing_asset.is_some(), expected == 0);
    }
    assert_eq!(run(true).await.unwrap().items.len(), 1);
    rt.updates()
        .set_app_skip_version(&app.app_id, Some("3.0.0"))
        .unwrap();
    assert!(run(false).await.unwrap().items.is_empty());
    let rest = |sha: &str, at: i64| {
        let db = state.db().unwrap();
        let url = crate::github::github_latest_release_endpoint("Acme", "Widget");
        let raw = json!({"tag_name":"v3.0.0","assets":[{"name":"widget.deb","digest":format!("sha256:{}",sha.repeat(64))}]});
        db.save_etag(&url, "rest", &raw.to_string(), at).unwrap();
        db.touch_etag(&url, at + 1).unwrap();
    };
    rest("A", crate::now_secs() + 1);
    rt.updates()
        .set_app_skip_version(&app.app_id, None)
        .unwrap();
    assert_eq!(rt.updates().get_cached_updates().unwrap().len(), 1);
    assert_eq!(run(false).await.unwrap().items.len(), 1);
    rt.updates().set_app_frozen(&app.app_id, true).unwrap();
    assert!(rt.updates().get_cached_updates().unwrap().is_empty());
    rt.updates().set_app_frozen(&app.app_id, false).unwrap();
    rt.updates().set_app_hidden(&app.app_id, true).unwrap();
    rt.updates().set_app_hidden(&app.app_id, false).unwrap();
    assert_eq!(rt.updates().get_cached_updates().unwrap().len(), 1);
    rest("b", crate::now_secs() + 3);
    rt.updates().set_app_hidden(&app.app_id, false).unwrap();
    assert!(rt.updates().get_cached_updates().unwrap().is_empty());
    assert!(run(false).await.unwrap().items.is_empty());
    assert_eq!(srv.hits(), 3);
}

#[tokio::test]
async fn offline_watch_uses_confirmed_publish_time_but_never_an_npm_version() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, mut row) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let srv = serve_concurrent(|raw| async move { Reply::ok(releases(&raw).to_string()) }).await;
    let src = sources(&srv.base);
    check_for_updates_inner(state, true, src).await.unwrap();
    {
        let db = state.db().unwrap();
        db.watch_app(&app.app_id, false).unwrap();
        let mut npm = app.clone();
        npm.app_id = "acme/node".into();
        npm.install_method = "npm".into();
        db.save_installed_app(&npm).unwrap();
        let item = Arc::make_mut(&mut row.item);
        item.app_id = npm.app_id.clone();
        item.latest_version = "9.0.0".into();
        db.save_update_check(&row).unwrap();
        db.watch_app(&npm.app_id, false).unwrap();
        db.init_watch_baseline(&npm.app_id, "v1.0.0").unwrap();
    }
    let report = check_watched_updates_inner(state, false, src)
        .await
        .unwrap();
    assert_eq!(report.items.len(), 1);
    assert_eq!(report.items[0].app_id, app.app_id);
    assert_eq!(srv.hits(), 1);
    let watched = state.db().unwrap().get_watched_apps().unwrap();
    let npm = watched.iter().find(|w| w.app_id == "acme/node").unwrap();
    assert_eq!(npm.last_notified_version.as_deref(), Some("v1.0.0"));
    let manual = check_watched_updates_inner(state, true, src).await.unwrap();
    assert!(manual
        .items
        .iter()
        .any(|row| row.app_id == "acme/node" && row.version == "v3.0.0"));
}

#[tokio::test]
async fn quota_after_success_keeps_first_page_and_reports_unconfirmed_repositories() {
    for watch in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (rt, mut app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
        let state = &rt.state;
        *state.github_token.lock().unwrap() = Some("fixture".into());
        {
            let db = state.db().unwrap();
            for i in 0..51 {
                if i > 0 {
                    app.app_id = format!("acme/tool{i}");
                }
                app.version = "v3.0.0".into();
                db.save_installed_app(&app).unwrap();
                db.watch_app(&app.app_id, false).unwrap();
            }
        }
        let srv = serve_concurrent(move |raw| async move {
            if raw.matches(":repository(").count() == 50 {
                let response = Reply::ok(releases(&raw).to_string());
                if watch {
                    response.header("x-ratelimit-remaining", "5")
                } else {
                    response
                }
            } else {
                Reply::status("429 Too Many Requests")
            }
        })
        .await;
        let src = sources(&srv.base);
        if watch {
            let report = check_watched_updates_inner(state, true, src).await.unwrap();
            assert_eq!(report.items.len(), 50);
            assert_eq!(report.unconfirmed, 1);
            assert!(report.rate_limited);
            assert_eq!(srv.hits(), 1);
        } else {
            let report = check_for_updates_inner(state, true, src).await.unwrap();
            assert!(report.items.is_empty());
            assert_eq!(report.unconfirmed, 1);
            assert!(report.rate_limited);
            assert_eq!(srv.hits(), 2);
        }
    }
}

#[tokio::test]
async fn login_during_anonymous_watch_cannot_send_remaining_requests_with_new_token() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    for i in 0..12 {
        state
            .db()
            .unwrap()
            .watch_app(&format!("acme/tool{i}"), false)
            .unwrap();
    }
    let srv = serve_concurrent(|_| async {
        Reply::ok(r#"{"tag_name":"v3.0.0","body":"notes","assets":[]}"#).header("etag", "new")
    })
    .await;
    let (result, _) = tokio::join!(biased;
        check_watched_updates_inner(state,true,sources(&srv.base)),
        async{*state.github_token.lock().unwrap()=Some("other".into());}
    );
    assert!(result.is_err());
    assert!((1..=6).contains(&srv.hits()));
    assert!(srv
        .requests()
        .iter()
        .all(|raw| !raw.to_lowercase().contains("authorization:")));
    for i in 0..12 {
        let endpoint = crate::github::github_latest_release_endpoint("acme", &format!("tool{i}"));
        assert!(state.db().unwrap().get_etag(&endpoint).unwrap().is_none());
    }
}

#[tokio::test]
async fn clearing_skip_while_query_runs_recomputes_report_and_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    rt.updates()
        .set_app_skip_version(&app.app_id, Some("3.0.0"))
        .unwrap();
    let srv = serve_concurrent(|raw| async move { Reply::ok(releases(&raw).to_string()) }).await;
    let (result, ()) = tokio::join!(biased;
        check_for_updates_inner(state,true,sources(&srv.base)),
        async {rt.updates().set_app_skip_version(&app.app_id,None).unwrap();}
    );
    assert_eq!(result.unwrap().items[0].latest_version, "v3.0.0");
    assert_eq!(
        rt.updates().get_cached_updates().unwrap()[0].latest_version,
        "v3.0.0"
    );
}

#[tokio::test]
async fn withdrawn_watch_does_not_replay_cached_version_or_a_placeholder() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let id = &app.app_id;
    let mut item = state.catalog.get_catalog_items().pop().unwrap();
    item.id = "acme/empty".into();
    item.owner = "acme".into();
    item.repo = "empty".into();
    item.default_version = "latest".into();
    state.catalog.update_items(vec![item]);
    {
        let db = state.db().unwrap();
        db.watch_app(id, false).unwrap();
        db.init_watch_baseline(id, "1.0.0").unwrap();
    }
    let srv = serve_concurrent(|_| async {
        Reply::ok(json!({"data":{"r0":{"latestRelease":null}}}).to_string())
    })
    .await;
    let run = |manual| check_watched_updates_inner(state, manual, sources(&srv.base));
    assert!(run(true).await.unwrap().items.is_empty());
    {
        let db = state.db().unwrap();
        db.watch_app("acme/empty", false).unwrap();
        db.init_watch_baseline("acme/empty", "build-a").unwrap();
    }
    let report = run(false).await.unwrap();
    assert!(report.items.is_empty());
    assert_eq!(report.unconfirmed, 0);
    assert_eq!(srv.hits(), 1);
    assert!(state
        .db()
        .unwrap()
        .get_watched_apps()
        .unwrap()
        .iter()
        .all(|w| w.last_notified_version.as_deref()
            == Some(if w.app_id == *id { "1.0.0" } else { "build-a" })));
}

#[tokio::test]
async fn watched_only_graphql_tag_survives_offline_without_replaying_catalog_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let id = "acme/other";
    let mut item = state.catalog.get_catalog_items().pop().unwrap();
    item.id = id.into();
    item.owner = "acme".into();
    item.repo = "other".into();
    item.default_version = "build-a".into();
    state.catalog.update_items(vec![item]);
    {
        let db = state.db().unwrap();
        db.watch_app(id, false).unwrap();
        db.init_watch_baseline(id, "build-a").unwrap();
    }
    let srv = serve_concurrent(|_| async {
        Reply::ok(
            json!({"data":{"r0":{"latestRelease":{"tagName":"build-b","publishedAt":null}}}})
                .to_string(),
        )
    })
    .await;
    let run = |manual| check_watched_updates_inner(state, manual, sources(&srv.base));
    assert_eq!(run(true).await.unwrap().items[0].version, "build-b");
    {
        let db = state.db().unwrap();
        db.set_watch_notified(id, "build-b", 1).unwrap();
        db.dismiss_watch_notification(id).unwrap();
    }
    assert!(run(false).await.unwrap().items.is_empty());
    assert_eq!(
        state.db().unwrap().get_watched_apps().unwrap()[0]
            .last_notified_version
            .as_deref(),
        Some("build-b")
    );
    assert_eq!(srv.hits(), 1);
}

#[tokio::test]
async fn nonempty_rollback_invalidates_skipped_update_before_rule_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    rt.updates()
        .set_app_skip_version(&app.app_id, Some("2.0.0"))
        .unwrap();
    state.db().unwrap().watch_app(&app.app_id, false).unwrap();
    let srv=serve_concurrent(|_|async{
        Reply::ok(json!({"data":{"r0":{"isPrivate":false,"latestRelease":{"tagName":"v1.0.0","publishedAt":null}}}}).to_string())
    }).await;
    check_watched_updates_inner(state, true, sources(&srv.base))
        .await
        .unwrap();
    assert!(state
        .db()
        .unwrap()
        .get_cached_update_version(&app.app_id)
        .unwrap()
        .is_none());
    rt.updates()
        .set_app_skip_version(&app.app_id, None)
        .unwrap();
    assert!(rt.updates().get_cached_updates().unwrap().is_empty());
    assert!(rt
        .updates()
        .check_inventory_updates(false)
        .await
        .unwrap()
        .items
        .is_empty());
    assert_eq!(srv.hits(), 1);
}

#[tokio::test]
async fn logout_removes_graphql_only_private_releases_and_installed_fallbacks() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let id = "acme/private";
    state.db().unwrap().watch_app(id, false).unwrap();
    let srv = serve_concurrent(|raw| async move {
        assert!(raw.contains("isPrivate"));
        let mut data = releases(&raw);
        data["data"]["r0"]["isPrivate"] = json!(true);
        Reply::ok(data.to_string())
    })
    .await;
    let src = sources(&srv.base);
    check_for_updates_inner(state, true, src).await.unwrap();
    assert_eq!(
        check_watched_updates_inner(state, true, src)
            .await
            .unwrap()
            .items
            .len(),
        1
    );
    {
        let db = state.db().unwrap();
        assert_eq!(db.private_release_ids().unwrap().len(), 2);
        assert!(db.get_app_detail(id, None).unwrap().is_none());
        assert!(db.get_repo_card(id).unwrap().is_none());
        crate::oauth::revoke_oauth_session(
            &state.catalog.context,
            &db,
            &state.github_token,
            crate::oauth::RevokeReason::ManualLogout,
        )
        .unwrap();
        assert!(db.get_cached_update_version(&app.app_id).unwrap().is_none());
        for key in [id, app.app_id.as_str()] {
            assert!(db.release_evidence(key).unwrap().is_none());
        }
        assert!(db.get_watched_apps().unwrap()[0]
            .last_notified_version
            .is_none());
    }
    assert!(check_watched_updates_inner(state, false, src)
        .await
        .unwrap()
        .items
        .is_empty());
    assert!(check_for_updates_inner(state, false, src)
        .await
        .unwrap()
        .items
        .is_empty());
    assert_eq!(srv.hits(), 2);
}

#[tokio::test]
async fn withdrawn_pending_item_stays_retired_during_daily_throttle() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    let id = app.app_id.as_str();
    let now = crate::now_secs();
    {
        let db = state.db().unwrap();
        db.set_setting("watch_notify_frequency", "daily").unwrap();
        db.watch_app(id, false).unwrap();
        db.set_watch_notified(id, "v2.0.0", now).unwrap();
        db.confirm_release(id, &Default::default(), now).unwrap();
        assert!(db.get_pending_watch_notifications().unwrap().is_empty());
        let next = crate::db::release_evidence::ReleaseEvidence {
            tag: Some("v3.0.0".into()),
            ..Default::default()
        };
        db.confirm_release(id, &next, now).unwrap();
    }
    assert!(rt
        .social()
        .check_watched_updates(false)
        .await
        .unwrap()
        .items
        .is_empty());
    let db = state.db().unwrap();
    assert_eq!(db.get_watch_last_notified_at(id).unwrap(), Some(now));
    assert!(!db.restore_watch_notification(id).unwrap());
    db.set_watch_notified(id, "v3.0.0", now + DAILY_NOTIFY_INTERVAL_SECONDS)
        .unwrap();
    assert_eq!(
        db.get_pending_watch_notifications().unwrap()[0].version,
        "v3.0.0"
    );
}

#[tokio::test]
async fn split_updates_keep_the_application_key_and_release_node_across_rest_graphql_and_cache() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    let mut item = crate::services::tests::sample_item(&app.app_id);
    item.release_repo = Some("org/builds".into());
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    let srv=serve_concurrent(|raw|async move {
        if raw.starts_with("POST /graphql") {
            assert!(raw.contains("builds"));
            let mut reply=releases(&raw);
            reply["data"]["r0"]["latestRelease"]["id"]=json!("node");
            Reply::ok(reply.to_string())
        } else {
            assert!(raw.starts_with("GET /repos/org/builds/releases/latest "));
            Reply::ok(json!({"node_id":"node","tag_name":"v3.0.0","assets":[],"published_at":"2099-01-01T00:00:00Z"}).to_string())
        }
    }).await;
    for (logged_in, force) in [(false, true), (true, true), (true, false)] {
        *state.github_token.lock().unwrap() = logged_in.then(|| "fixture".into());
        let mut stream = crate::event_stream::CoreEventStream::new(rt.clone());
        let result = check_for_updates_inner(state, force, sources(&srv.base))
            .await
            .unwrap();
        let row = &result.items[0];
        let mut published = std::iter::from_fn(|| stream.try_event()).filter_map(|delivery| {
            if let CoreEvent::UpdateItemFound(item) = delivery.event {
                Some(item)
            } else {
                None
            }
        });
        if force {
            assert!(Arc::ptr_eq(&published.next().unwrap(), row));
        }
        assert!(published.next().is_none());
        assert_eq!(row.app_id, app.app_id);
        let target = row.release_target.as_ref().unwrap();
        assert_eq!(target.repo, "org/builds");
        assert_eq!(target.id, "node");
        assert_eq!(target.tag, "v3.0.0");
    }
    assert_eq!(srv.hits(), 2);
}

#[tokio::test]
async fn split_watch_retries_unknown_404_and_withdraws_only_on_readable_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, app, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    let state = &rt.state;
    let mut item = crate::services::tests::sample_item(&app.app_id);
    item.release_repo = Some("other/builds".into());
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    state.db().unwrap().watch_app(&app.app_id, false).unwrap();
    let srv = serve_concurrent(|raw| async move {
        assert!(raw.starts_with("GET /repos/other/builds/releases/latest "));
        Reply::ok(
            r#"{"id":55,"tag_name":"v4.0.0","assets":[],"published_at":"2099-01-01T00:00:00Z"}"#,
        )
    })
    .await;
    let report = check_watched_updates_inner(state, true, sources(&srv.base))
        .await
        .unwrap();
    assert_eq!(report.items[0].app_id, app.app_id);
    for readable in [false, true] {
        let failed = serve_concurrent(move |raw| async move {
            assert!(raw.starts_with("GET /repos/other/builds/releases"));
            if readable && raw.contains("?per_page=100") {
                Reply::ok("[]")
            } else {
                Reply::status("404 Not Found")
            }
        })
        .await;
        let _ = check_for_updates_inner(state, true, sources(&failed.base)).await;
        assert_eq!(failed.hits(), 2);
        assert_eq!(
            state
                .db()
                .unwrap()
                .release_evidence(&app.app_id)
                .unwrap()
                .unwrap()
                .tag
                .is_none(),
            readable
        );
    }
}
