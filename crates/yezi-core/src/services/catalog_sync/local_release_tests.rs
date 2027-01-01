use super::*;
use crate::github::local_releases::refresh_local_releases;
use crate::test_support::{serve, Reply};
use serde_json::json;

fn local_state() -> AppState {
    let db = Database::open_in_memory().unwrap();
    for repo in ["a", "b", "draft"] {
        let item = serde_json::from_value(json!({
            "id":format!("org/{repo}"), "name":repo,"owner":"org","repo":repo,
            "icon":"","icon_bg":"","description":"app","category":"dev","category_name":"Dev",
            "aliases":[],"default_version":"latest","license":"MIT","stars":1,"forks":0,
            "is_verified":false,"platforms":["windows"],"homepage":"https://example.org",
            "identifiers":{"windows":["app.exe"]},"released_at":"2026-01-01"
        }))
        .unwrap();
        db.upsert_custom_app_payload(&item).unwrap();
        if repo != "draft" {
            db.mark_custom_app_collected(&item.id).unwrap();
        }
    }
    let catalog = CatalogService::new_empty();
    catalog.sync_from_db(&db).unwrap();
    AppState::test_with(db, catalog)
}

fn repo() -> serde_json::Value {
    json!({"isPrivate":false, "stargazerCount":45,"forkCount":3,
        "latestRelease":{"tagName":"v2","publishedAt":"2026-12-22T01:00:00+08:00"}})
}

#[tokio::test]
async fn catalog_notification_and_startup_token_precede_slow_local_releases() {
    use crate::events::CoreEvent;
    use tokio::time::timeout;
    let state = std::sync::Arc::new(local_state());
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let api = crate::services::CatalogFacade {
        state: state.clone(),
    };
    let mut events = state.events.subscribe();
    let (release, wait) = tokio::sync::watch::channel(false);
    let graphql = crate::test_support::serve_concurrent(move |_| {
        let mut wait = wait.clone();
        async move {
            wait.wait_for(|ready| *ready).await.unwrap();
            Reply::ok(json!({"data":{"r0":repo(),"r1":repo()}}).to_string())
        }
    })
    .await;
    let manifest = serve(|_| Reply::ok("[]")).await;
    let config = crate::config::CatalogConfig {
        default_source_url: manifest.base.clone(),
        ..Default::default()
    };
    let limit = Duration::from_secs(3);
    let result = timeout(
        limit,
        api.sync_documents_from(
            api.catalog_sources().unwrap().revision,
            false,
            false,
            &|_| panic!("unexpected document"),
            &config,
            &graphql.base,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(result.updated);
    assert!(matches!(events.try_recv(), Ok(CoreEvent::CatalogSynced)));
    let first = state.startup_catalog_synced.pending().unwrap();
    release.send(true).unwrap();
    timeout(limit, async {
        while !matches!(events.recv().await.unwrap(), CoreEvent::CatalogSynced) {}
    })
    .await
    .unwrap();
    assert_eq!(graphql.hits(), 1);
    assert!(!state.startup_catalog_synced.acknowledge(first));
    assert_eq!(
        state
            .catalog
            .get_catalog_item("org/a")
            .unwrap()
            .default_version,
        "v2"
    );
}

#[tokio::test]
async fn daily_local_batch_skips_drafts_retries_only_failed_rows_and_respects_withdrawal() {
    let state = local_state();
    let first = serve(|_| Reply::ok(json!({"data":{"r0":repo(),"r1":repo()}}).to_string())).await;
    let day = "2026-12-22";
    let refresh = || refresh_local_releases(&state, day, &first.base);
    assert!(!refresh().await.unwrap());
    assert_eq!(first.hits(), 0);
    *state.github_token.lock().unwrap() = Some("fixture".into());
    assert!(refresh().await.unwrap());
    assert!(!refresh().await.unwrap());
    assert_eq!(first.hits(), 1);
    let request = &first.requests()[0];
    assert!(request.contains("POST /graphql"));
    assert!(
        request.contains("publishedAt")
            && request.contains("r1:repository")
            && !request.contains("draft")
    );
    let item = || state.catalog.get_catalog_item("org/a").unwrap();
    assert_eq!(item().released_at.as_deref(), Some("2026-12-21"));
    assert_eq!(item().default_version, "v2");
    assert_eq!((item().stars, item().forks), (45, 3));
    assert!(state
        .db()
        .unwrap()
        .list_custom_apps(false)
        .unwrap()
        .iter()
        .all(|entry| entry.item.released_at.is_none()));
    let next = "2026-12-23";
    let fail = serve(|_| Reply::status("503 Unavailable")).await;
    assert!(!refresh_local_releases(&state, next, &fail.base)
        .await
        .unwrap());
    assert!(item().released_at.is_some());
    let partial = serve(|_| {
        let mut withdrawn = repo();
        withdrawn["latestRelease"] = json!(null);
        Reply::ok(
            json!({"data":{"r0":withdrawn,"r1":withdrawn},
            "errors":[{"path":["r1","latestRelease"]}]})
            .to_string(),
        )
    })
    .await;
    assert!(refresh_local_releases(&state, next, &partial.base)
        .await
        .unwrap());
    assert_eq!(item().released_at, None);
    #[cfg(yezi_desktop)]
    {
        {
            let db = state.db().unwrap();
            db.watch_app("org/a", false).unwrap();
            db.init_watch_baseline("org/a", "v1").unwrap();
        }
        let report = crate::services::updates_check::check_watched_updates(&state, false)
            .await
            .unwrap();
        assert!(report.items.is_empty());
        assert_eq!(
            state.db().unwrap().get_watched_apps().unwrap()[0]
                .last_notified_version
                .as_deref(),
            Some("v1")
        );
    }
    assert!(state
        .catalog
        .get_catalog_item("org/b")
        .unwrap()
        .released_at
        .is_some());
    assert_eq!(
        state.db().unwrap().pending_local_releases(next).unwrap(),
        ["org/b"]
    );
    // org/b 的数据没有变化：只补记同步日，不通知界面重载。
    assert!(!refresh_local_releases(&state, next, &first.base)
        .await
        .unwrap());
    assert!(!first.requests()[1].contains("r1:repository"));
    assert!(state
        .db()
        .unwrap()
        .pending_local_releases(next)
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn daily_refresh_does_not_invalidate_an_inflight_detail_request() {
    let state = local_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let (started, detail_started) = tokio::sync::oneshot::channel();
    let started = std::sync::Mutex::new(Some(started));
    let (release, released) = tokio::sync::watch::channel(false);
    let rest = crate::test_support::serve_concurrent(move |raw| {
        if let Some(started) = started.lock().unwrap().take() {
            let _ = started.send(());
        }
        let mut released = released.clone();
        async move {
            let _ = released.wait_for(|open| *open).await;
            if raw.starts_with("GET /repos/other/tool ") {
                return Reply::ok(
                    json!({"name":"tool","full_name":"other/tool","description":"Tool",
                        "stargazers_count":9,"forks_count":1,"private":false,
                        "visibility":"public","default_branch":"main"})
                    .to_string(),
                );
            }
            Reply::status("404 Not Found")
        }
    })
    .await;
    let graphql = serve(|_| Reply::ok(json!({"data":{"r0":repo(),"r1":repo()}}).to_string())).await;
    let sources = crate::repositories::DetailSources {
        github_api_base: Some(&rest.base),
        forge: None,
    };
    let (detail, _) = tokio::join!(
        crate::repositories::detail_service::resolve_app_detail(
            &state,
            sources,
            "other/tool",
            false
        ),
        async {
            detail_started.await.unwrap();
            assert!(refresh_local_releases(&state, "2026-12-22", &graphql.base)
                .await
                .unwrap());
            release.send(true).unwrap();
        }
    );
    assert_eq!(detail.unwrap().core.stars, 9);
    assert_eq!(state.catalog.get_catalog_item("org/a").unwrap().stars, 45);
}

/// 等待后台刷新写入 `stars`；超时说明没有触发。
async fn wait_for_stars(state: &AppState, stars: u64) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while state.catalog.get_catalog_item("org/a").unwrap().stars != stars {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("local refresh never reached {stars} stars"));
}

#[tokio::test]
async fn local_library_refreshes_after_login_without_waiting_for_the_next_check() {
    let state = local_state();
    let server = serve(|_| Reply::ok(json!({"data":{"r0":repo(),"r1":repo()}}).to_string())).await;
    let changes = std::cell::Cell::new(0);
    let hour = std::time::Duration::from_secs(3600);
    tokio::select! {
        _ = keep_local_releases_fresh(&state, &server.base, hour, || changes.set(changes.get() + 1)) => {}
        _ = async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            assert_eq!(server.hits(), 0);
            crate::services::oauth::store_oauth_login(&state, "fixture", None).unwrap();
            wait_for_stars(&state, 45).await;
        } => {}
    }
    assert_eq!((server.hits(), changes.get()), (1, 1));
}

#[tokio::test]
async fn running_app_refreshes_once_per_cycle_day() {
    let state = local_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let served = std::sync::atomic::AtomicU64::new(100);
    let server = serve(move |_| {
        let mut row = repo();
        row["stargazerCount"] = json!(served.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        Reply::ok(json!({"data":{"r0":row,"r1":row}}).to_string())
    })
    .await;
    let period = std::time::Duration::from_millis(20);
    tokio::select! {
        _ = keep_local_releases_fresh(&state, &server.base, period, || {}) => {}
        _ = async {
            wait_for_stars(&state, 100).await;
            tokio::time::sleep(period * 5).await;
            assert_eq!(server.hits(), 1, "同一同步日内不重复请求");
            state
                .db()
                .unwrap()
                .exec_write("UPDATE local_release_cache SET cycle_day='2000-01-01'", [])
                .unwrap();
            wait_for_stars(&state, 101).await;
        } => {}
    }
    assert_eq!(server.hits(), 2);
}

#[tokio::test]
async fn local_release_reaches_the_feed_and_graduation_wins_over_a_late_result() {
    let state = local_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let today = crate::date_utils::format_epoch_secs_ymd(crate::now_secs());
    let stamp = format!("{today}T00:00:00Z");
    let server = serve(move |_| {
        let mut row = repo();
        row["latestRelease"]["publishedAt"] = json!(stamp);
        Reply::ok(json!({"data":{"r0":row,"r1":row}}).to_string())
    })
    .await;
    let feed = || {
        crate::services::get_latest_catalog_apps(
            &state,
            crate::services::LatestWindow::RecentReleases,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    assert_eq!(feed().total, 0);
    assert!(refresh_local_releases(&state, &today, &server.base)
        .await
        .unwrap());
    let page = feed();
    assert_eq!(page.total, 2);
    assert_eq!(
        page.items[0].core.released_at.as_deref(),
        Some(today.as_str())
    );
    assert_eq!(server.hits(), 1);
    let next = crate::date_utils::format_epoch_secs_ymd(crate::now_secs() + 86_400);
    let (result, _) = tokio::join!(biased;
        refresh_local_releases(&state, &next, &server.base),
        async {
            let db = state.db().unwrap();
            db.with_immediate_transaction(|| {
                db.retire_custom_apps_in_tx(&["org/a".to_owned()])?;
                db.bump_catalog_projection_revision_in_tx()
            }).unwrap();
            state.catalog.sync_from_db(&db).unwrap();
        }
    );
    assert!(!result.unwrap());
    assert_eq!(feed().total, 1);
    let db = state.db().unwrap();
    assert_eq!(db.pending_local_releases(&next).unwrap(), ["org/b"]);
    assert!(!db
        .record_exists("SELECT 1 FROM local_release_cache WHERE app_id='org/a'", [])
        .unwrap());
}

#[tokio::test]
async fn changed_credentials_discard_inflight_local_release_results() {
    let state = local_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let server = serve(|_| Reply::ok(json!({"data":{"r0":repo()}}).to_string())).await;
    let (res, _) = tokio::join!(biased;
        refresh_local_releases(&state,"2026-12-22",&server.base),
        async { *state.github_token.lock().unwrap() = None; }
    );
    assert!(res.is_err());
    assert_eq!(server.hits(), 1);
    assert_eq!(
        state.catalog.get_catalog_item("org/a").unwrap().released_at,
        None
    );
}

#[tokio::test]
async fn rate_limited_local_batch_keeps_successes_and_stops_before_next_page() {
    for partial in [false, true] {
        let state = local_state();
        *state.github_token.lock().unwrap() = Some("fixture".into());
        {
            let db = state.db().unwrap();
            let mut item = db.get_custom_app("org/a").unwrap().unwrap().item;
            for i in 0..49 {
                item.repo = format!("z{i}");
                item.id = format!("org/z{i}");
                db.upsert_custom_app_payload(&item).unwrap();
                db.mark_custom_app_collected(&item.id).unwrap();
            }
        }
        let srv = crate::test_support::serve_concurrent(move |request| async move {
            assert!(request.contains("r49:repository"));
            let body = if partial {
                json!({"data":{"r0":repo()},"errors":[{"type":"RATE_LIMITED","path":["r1"]}]})
            } else {
                json!({"message":"You have exceeded a secondary rate limit."})
            };
            Reply::ok(body.to_string())
        })
        .await;
        let day = "2026-12-24";
        assert_eq!(
            refresh_local_releases(&state, day, &srv.base)
                .await
                .unwrap(),
            partial
        );
        assert_eq!(srv.hits(), 1);
        let pending = state.db().unwrap().pending_local_releases(day).unwrap();
        assert_eq!(pending.len(), if partial { 50 } else { 51 });
        assert_eq!(pending.contains(&"org/a".to_string()), !partial);
    }
}

#[tokio::test]
async fn review_probe_late_detail_cannot_undo_newer_local_release() {
    delayed_detail("v1", false, false).await;
}

#[tokio::test]
async fn same_tag_refresh_retains_new_stats() {
    delayed_detail("v2", false, false).await;
}

#[tokio::test]
async fn release_conflict_still_reuses_readme() {
    delayed_detail("v1", true, false).await;
}

#[tokio::test]
async fn delayed_same_tag_detail_cannot_roll_back_republished_time() {
    delayed_detail("v2", false, true).await;
}

async fn delayed_detail(tag: &'static str, variants: bool, republished: bool) {
    let state = local_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    {
        let db = state.db().unwrap();
        let mut item = db.get_custom_app("org/a").unwrap().unwrap().item;
        item.icon = "https://example.test/tool.png".into();
        db.upsert_custom_app_payload(&item).unwrap();
        db.mark_custom_app_collected(&item.id).unwrap();
        state.catalog.sync_from_db(&db).unwrap();
    }
    let (started, detail_started) = tokio::sync::oneshot::channel();
    let started = std::sync::Mutex::new(Some(started));
    let (release, released) = tokio::sync::watch::channel(false);
    let rest = crate::test_support::serve_concurrent(move |raw| {
        let mut released = released.clone();
        if raw.contains("/readme ") {
            if let Some(tx) = started.lock().unwrap().take() {
                let _ = tx.send(());
            }
        }
        async move {
            if raw.contains("/readme ") {
                let _ = released.wait_for(|open| *open).await;
                return Reply::ok("# Test").header("ETag", r#""0123456789012345678901234567890123456789""#);
            }
            if raw.contains("/contents?ref=HEAD") {
                return Reply::ok(r#"[{"path":"README.md","name":"README.md","type":"file","sha":"0123456789012345678901234567890123456789"}]"#);
            }
            if raw.contains("/contents/README.md") {
                return Reply::ok("# Test");
            }
            if raw.contains("/releases/latest ") {
                let release = json!({
                    "tag_name": tag, "body": "notes", "published_at": if tag=="v2" && !republished {"2026-12-21T17:00:00Z"}else{"2026-11-13T00:00:00Z"},
                    "assets": [{
                        "name": "app-setup.exe", "size": 20000000,
                        "browser_download_url": "https://github.com/org/a/releases/download/v1/app-setup.exe"
                    }]
                });
                return Reply::ok(release.to_string()).header("ETag", "\"old\"");
            }
            let info = json!({
                "name": "a", "full_name": "org/a", "description": "app",
                "stargazers_count": 9, "forks_count": 1, "private": false,
                "visibility": "public", "default_branch": "main"
            });
            Reply::ok(info.to_string())
        }
    }).await;
    let graphql = serve(|_| Reply::ok(json!({"data":{"r0":repo(),"r1":repo()}}).to_string())).await;
    let sources = crate::repositories::DetailSources {
        github_api_base: Some(&rest.base),
        forge: None,
    };
    let (detail, _, files) = tokio::join!(
        crate::repositories::detail_service::resolve_app_detail(&state, sources, "org/a", false),
        async {
            tokio::time::timeout(std::time::Duration::from_secs(5), detail_started)
                .await
                .unwrap()
                .unwrap();
            assert!(refresh_local_releases(&state, "2026-12-22", &graphql.base)
                .await
                .unwrap());
            assert_eq!(
                state
                    .catalog
                    .get_catalog_item("org/a")
                    .unwrap()
                    .default_version,
                "v2"
            );
            release.send(true).unwrap();
        },
        async {
            if variants {
                crate::repositories::detail_service::resolve_readme_variants(
                    &state, sources, "org/a", false,
                )
                .await
                .unwrap()
            } else {
                Vec::new()
            }
        }
    );
    if variants {
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].markdown, "# Test");
        assert!(state
            .db()
            .unwrap()
            .get_cached_payload("https://api.github.com/repos/org/a/readme")
            .unwrap()
            .is_none());
        assert!(!rest
            .requests()
            .iter()
            .any(|r| r.contains("/contents/README.md")));
    }
    if republished {
        let db = state.db().unwrap();
        let known = db.release_evidence("org/a").unwrap().unwrap();
        assert_eq!(known.date().as_deref(), Some("2026-12-21"));
        assert_eq!(
            state.catalog.get_catalog_item("org/a").unwrap().released_at,
            known.date()
        );
        assert!(db
            .get_etag("https://api.github.com/repos/org/a/releases/latest")
            .unwrap()
            .is_none());
        assert_eq!(
            rest.requests()
                .iter()
                .filter(|r| r.contains("/releases/latest "))
                .count(),
            1
        );
    }
    if tag == "v2" && !republished {
        let item = state.catalog.get_catalog_item("org/a").unwrap();
        assert_eq!((item.stars, item.forks), (45, 3));
        let detail = detail.unwrap();
        assert_eq!((detail.core.stars, detail.core.forks), (45, 3));
        assert_ne!(detail.is_stale, Some(true));
        return;
    }
    assert_eq!(detail.unwrap().is_stale, Some(true));
    assert!(state
        .db()
        .unwrap()
        .get_app_detail("org/a", Some(3600))
        .unwrap()
        .is_none());
    assert_eq!(
        state
            .catalog
            .get_catalog_item("org/a")
            .unwrap()
            .default_version,
        "v2"
    );
}

#[tokio::test]
async fn delayed_daily_sync_cannot_roll_back_manual_release_but_updates_other_repositories() {
    use crate::repositories::detail_service::{UpdateBatch, UpdateKind, UpdateTarget};
    let state = local_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let (release, wait) = tokio::sync::watch::channel(false);
    let daily = crate::test_support::serve_concurrent(move |_| {
        let mut wait = wait.clone();
        async move {
            wait.wait_for(|ready| *ready).await.unwrap();
            Reply::ok(json!({"data":{"r0":repo(),"r1":repo()}}).to_string())
        }
    })
    .await;
    let manual = serve(|_| {
        Reply::ok(
            json!({"data":{"r0":{"latestRelease":{"tagName":"v3","publishedAt":null}}}})
                .to_string(),
        )
    })
    .await;
    let day = "2026-12-23";
    let (updated, ()) = tokio::join!(biased;
        refresh_local_releases(&state,day,&daily.base),
        async {
            let mut batch=UpdateBatch::new(&state,true,UpdateKind::Watched).unwrap();
            let rows=batch.fetch(&state,Some(&manual.base),&[UpdateTarget{id:"org/a",asset:None}]).await.unwrap();
            assert_eq!(rows["org/a"].tag,"v3");
            release.send(true).unwrap();
        }
    );
    assert!(updated.unwrap());
    let db = state.db().unwrap();
    assert_eq!(db.pending_local_releases(day).unwrap(), ["org/a"]);
    for _ in 0..2 {
        let a = state.catalog.get_catalog_item("org/a").unwrap();
        assert_eq!(a.default_version, "v3");
        assert_eq!(a.released_at, None);
        assert_eq!(
            state
                .catalog
                .get_catalog_item("org/b")
                .unwrap()
                .default_version,
            "v2"
        );
        state.catalog.sync_from_db(&db).unwrap();
    }
}

#[tokio::test]
async fn split_local_release_uses_independent_aliases_and_retains_last_success() {
    let state = local_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let mut item = state.catalog.get_catalog_item("org/a").unwrap();
    item.release_repo = Some("other/downloads".into());
    state
        .catalog
        .save_custom_draft(&state.db().unwrap(), item)
        .unwrap();
    let srv=serve(|_|Reply::ok(json!({"data":{
        "r0":{"isPrivate":false,"stargazerCount":12,"forkCount":2},
        "r2":repo(),"r1":{"isPrivate":false,"latestRelease":{"id":"a2","tagName":"a-v2","publishedAt":"2026-02-02T03:00:00Z"}}
    }}).to_string())).await;
    assert!(refresh_local_releases(&state, "2026-02-03", &srv.base)
        .await
        .unwrap());
    assert!(srv.requests()[0].contains("downloads"));
    let saved = || state.catalog.get_catalog_item("org/a").unwrap();
    assert_eq!(
        (saved().stars, saved().default_version),
        (12, "a-v2".into())
    );
    let partial = serve(|_| {
        Reply::ok(
            json!({"data":{
        "r0":{"isPrivate":false,"stargazerCount":43,"forkCount":2},
        "r2":repo(),"r1":null
    },"errors":[{"path":["r1"]}]})
            .to_string(),
        )
    })
    .await;
    assert!(refresh_local_releases(&state, "2026-02-04", &partial.base)
        .await
        .unwrap());
    assert_eq!(
        (saved().stars, saved().default_version),
        (43, "a-v2".into())
    );
}

#[tokio::test]
async fn split_daily_same_tag_late_node_cannot_replace_newer_release() {
    let state = local_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let (release, wait) = tokio::sync::watch::channel(false);
    let daily = crate::test_support::serve_concurrent(move |_| {
        let mut wait = wait.clone();
        async move {
            wait.wait_for(|ready| *ready).await.unwrap();
            let mut old = repo();
            old["latestRelease"] = json!({"tagName":"v2","id":"old","publishedAt":null});
            Reply::ok(json!({"data":{"r0":old,"r1":repo()}}).to_string())
        }
    })
    .await;
    let (updated, ()) = tokio::join!(biased;
        refresh_local_releases(&state, "2026-12-23", &daily.base),
        async {
            let current = crate::db::release_evidence::ReleaseEvidence {
                tag: Some("v2".into()), release_id: Some("new".into()), ..Default::default()
            };
            state.db().unwrap().confirm_release("org/a", &current, crate::now_secs()).unwrap();
            release.send(true).unwrap();
        }
    );
    assert!(updated.unwrap());
    let db = state.db().unwrap();
    assert_eq!(
        db.release_evidence("org/a")
            .unwrap()
            .unwrap()
            .release_id
            .as_deref(),
        Some("new")
    );
    assert_eq!(db.pending_local_releases("2026-12-23").unwrap(), ["org/a"]);
}
