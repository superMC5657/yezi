use super::*;
use crate::services::{tests::sample_item, DetailFacade, SocialFacade};
use crate::test_support::{serve, serve_concurrent, Reply, TestServer};
use serde_json::json;
use std::{sync::Arc, time::Duration};

const APP: &str = "acme/tool";

fn state(dir: &tempfile::TempDir) -> Arc<AppState> {
    let db = crate::db::Database::open(dir.path().join("fixture.db")).unwrap();
    let catalog = crate::github::CatalogService::new_empty();
    catalog.sync_from_db(&db).unwrap();
    Arc::new(AppState::test_with_dir(db, catalog, dir.path().into()))
}

fn catalog(state: &AppState, split: bool) {
    let mut item = sample_item(APP);
    item.release_repo = split.then(|| "builds/release".into());
    item.description = "目录简介".into();
    item.platforms = vec!["android".into()];
    item.icon = "https://fixture.invalid/tool.png".into();
    item.released_at = Some("2020-01-01".into());
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
}

fn sources(server: &TestServer) -> DetailSources<'_> {
    DetailSources {
        github_api_base: Some(&server.base),
        forge: None,
    }
}

async fn server(asset: Option<&'static str>) -> TestServer {
    serve(move |raw| {
        if raw.starts_with("GET /repos/builds/release/releases/latest ") {
            let assets = asset.into_iter().map(|name| json!({
                "id": 22, "name": name, "size": 45_000_000,
                "browser_download_url": format!("https://github.com/builds/release/releases/download/v2/{name}")
            })).collect::<Vec<_>>();
            return Reply::ok(json!({
                "id": 7, "tag_name": "v2", "body": "说明", "assets": assets,
                "published_at":"2026-09-03T01:20:00+08:00"
            }).to_string()).header("etag", "fixture");
        }
        if raw.starts_with("GET /repos/acme/tool ") {
            return Reply::ok(r#"{"stargazers_count":12,"private":false}"#);
        }
        Reply::ok("# Source")
    }).await
}

#[tokio::test]
async fn catalog_ttl_never_turns_asset_reads_into_network_requests() {
    let root = tempfile::tempdir().unwrap();
    let app = state(&root);
    catalog(&app, true);
    let api = server(Some("Tool.apk")).await;
    let read = |mode| browse_from(&app, APP, mode, sources(&api), None);
    assert_eq!(
        read(BrowseMode::Normal).await.unwrap().status,
        BrowseStatus::Available
    );
    let hits = api.hits();
    assert!(hits > 0);
    assert_eq!(
        app.db().unwrap().get_detail_cache_ttl_minutes(),
        crate::config::get_project_config().cache.detail_ttl_minutes
    );
    app.db()
        .unwrap()
        .set_setting("detail_cache_ttl_minutes", "0")
        .unwrap();
    let social = SocialFacade { state: app.clone() };
    assert!(social.toggle_favorite(APP).unwrap());
    assert_eq!(social.favorite_apps().await.unwrap().len(), 1);
    assert_eq!(
        read(BrowseMode::Cached).await.unwrap().version.as_deref(),
        Some("v2")
    );
    assert_eq!(api.hits(), hits);
    read(BrowseMode::Normal).await.unwrap();
    let checked = api.hits();
    assert!(checked > hits);
    app.db()
        .unwrap()
        .set_setting("detail_cache_ttl_minutes", "1440")
        .unwrap();
    read(BrowseMode::Normal).await.unwrap();
    assert_eq!(api.hits(), checked);
    read(BrowseMode::Refresh).await.unwrap();
    assert!(api.hits() > checked);
}

#[tokio::test]
async fn browse_detail_split_source_expiry_failure_and_offline_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first = state(&dir);
    catalog(&first, true);
    let detail = DetailFacade {
        state: first.clone(),
    };
    let social = SocialFacade {
        state: first.clone(),
    };
    let local = detail
        .browse_detail("Acme/TOOL", BrowseMode::Cached)
        .await
        .unwrap();
    assert_eq!(local.status, BrowseStatus::Uncached);
    assert_eq!(local.release_repo, "builds/release");
    assert_eq!(local.description, "目录简介");
    assert!(local.version.is_none() && local.has_apk.is_none());

    let api = server(Some("Tool.apk")).await;
    let live = browse_from(&first, APP, BrowseMode::Normal, sources(&api), None)
        .await
        .unwrap();
    assert!(!api.requests().join("").contains("/acme/tool/releases/"));
    assert_eq!(live.app_id, APP);
    assert_eq!(live.status, BrowseStatus::Available);
    assert_eq!(live.has_apk, Some(true));
    assert_eq!(live.version.as_deref(), Some("v2"));
    assert_eq!(live.released_at.as_deref(), Some("2026-09-02"));
    assert_eq!(live.changelog, "说明");
    assert!(!serde_json::to_string(&live).unwrap().contains("download"));
    let hits = api.hits();
    let fresh = browse_from(&first, APP, BrowseMode::Normal, sources(&api), None)
        .await
        .unwrap();
    assert_eq!(fresh.has_apk, Some(true));
    assert_eq!(hits, api.hits());
    assert!(social.toggle_favorite("Acme/TOOL").unwrap());
    first.db().unwrap().touch_app_detail(APP, 1).unwrap();
    drop((first, detail, social));

    let second = state(&dir);
    let detail = DetailFacade {
        state: second.clone(),
    };
    let social = SocialFacade {
        state: second.clone(),
    };
    let rows = social.favorite_apps().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].core.id, APP);
    let local = detail.browse_detail(APP, BrowseMode::Cached).await.unwrap();
    assert!(local.is_stale);
    assert_eq!(local.release_repo, live.release_repo);
    assert_eq!(local.version, live.version);
    assert_eq!(local.released_at, live.released_at);
    assert_eq!(local.changelog, live.changelog);
    assert_eq!(local.has_apk, None);
    let failed = serve(|_| Reply::status("403 Forbidden")).await;
    let fallback = browse_from(&second, APP, BrowseMode::Normal, sources(&failed), None)
        .await
        .unwrap();
    assert_eq!(fallback.status, BrowseStatus::Unavailable);
    assert_eq!(fallback.cached_at, Some(1));
    assert!(fallback.is_stale);
    assert_eq!(fallback.version, live.version);
    assert!(failed
        .requests()
        .iter()
        .any(|r| r.to_lowercase().contains("if-none-match:")));
    catalog(&second, false);
    let changed = detail.browse_detail(APP, BrowseMode::Cached).await.unwrap();
    assert_eq!(changed.release_repo, APP);
    assert_eq!(changed.status, BrowseStatus::Uncached);
    assert_eq!(changed.catalog_version.as_deref(), Some("v1.0.0"));
    assert_eq!(changed.catalog_released_at.as_deref(), Some("2020-01-01"));
    assert!(changed.version.is_none() && changed.released_at.is_none());
    second
        .db()
        .unwrap()
        .touch_app_detail(APP, crate::now_secs())
        .unwrap();
    let current = serve(|raw| {
        if raw.starts_with("GET /repos/acme/tool/releases/latest ") {
            return Reply::ok(r#"{"id":8,"tag_name":"v3","assets":[]}"#);
        }
        Reply::ok("{}")
    })
    .await;
    let refreshed = browse_from(&second, APP, BrowseMode::Normal, sources(&current), None)
        .await
        .unwrap();
    assert_eq!(refreshed.release_repo, APP);
    assert_eq!(refreshed.version.as_deref(), Some("v3"));
    assert!(!social.toggle_favorite(APP).unwrap());
    drop((detail, social, second));
    assert!(SocialFacade { state: state(&dir) }
        .favorite_apps()
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn browse_detail_incomplete_cached_release_requires_revalidation() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    catalog(&state, true);
    state
        .db()
        .unwrap()
        .conn()
        .execute(
            "INSERT INTO app_details(app_id,name,owner,repo,latest_version,cached_at,release_json)
         VALUES (?1,'Tool','acme','tool','',?2,?3)",
            (
                APP,
                crate::now_secs(),
                r#"{"repo":"builds/release","status":"available","id":"7"}"#,
            ),
        )
        .unwrap();
    let cached = browse_detail(&state, APP, BrowseMode::Cached)
        .await
        .unwrap();
    assert_eq!(cached.status, BrowseStatus::Unavailable);
    let api = server(None).await;
    let live = browse_from(&state, APP, BrowseMode::Normal, sources(&api), None)
        .await
        .unwrap();
    assert_eq!(live.version.as_deref(), Some("v2"));
    assert!(api.hits() > 0);
}

#[tokio::test]
async fn browse_detail_android_declaration_does_not_prove_an_apk() {
    for asset in [Some("Tool-Setup.exe"), None] {
        let dir = tempfile::tempdir().unwrap();
        let state = state(&dir);
        catalog(&state, true);
        let api = server(asset).await;
        let row = browse_from(&state, APP, BrowseMode::Refresh, sources(&api), None)
            .await
            .unwrap();
        assert_eq!(row.status, BrowseStatus::Available);
        assert_eq!(row.has_apk, Some(false));
    }
}

#[tokio::test]
async fn browse_detail_same_repo_requires_confirmation_only_for_explicit_status() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    catalog(&state, false);
    let denied = serve(|_| Reply::status("404 Not Found")).await;
    assert!(
        browse_from(&state, APP, BrowseMode::Normal, sources(&denied), None)
            .await
            .is_err()
    );
    let api = serve(|raw| {
        if raw.starts_with("GET /repos/acme/tool/releases?") {
            return Reply::ok("[]");
        }
        Reply::status("404 Not Found")
    })
    .await;
    state
        .scope(detail_service::resolve_app_detail(
            &*state,
            sources(&api),
            APP,
            true,
        ))
        .await
        .unwrap();
    assert!(!api.requests().join("").contains("/releases?"));
    let row = browse_from(&state, APP, BrowseMode::Normal, sources(&api), None)
        .await
        .unwrap();
    assert_eq!(row.status, BrowseStatus::Empty);
    assert!(row.version.is_none() && row.released_at.is_none() && row.has_apk.is_none());
    let hits = api.hits();
    drop(state);
    let reopened = self::state(&dir);
    for mode in [BrowseMode::Cached, BrowseMode::Normal] {
        let again = browse_from(&reopened, APP, mode, sources(&api), None)
            .await
            .unwrap();
        assert_eq!(again.status, BrowseStatus::Empty);
        assert!(!again.is_stale);
        assert_eq!(api.hits(), hits);
    }
    reopened.db().unwrap().touch_app_detail(APP, 1).unwrap();
    let expired = browse_detail(&reopened, APP, BrowseMode::Cached)
        .await
        .unwrap();
    assert!(expired.is_stale);
    assert_eq!(expired.status, BrowseStatus::Unavailable);
}

#[tokio::test]
async fn browse_detail_timeout_keeps_the_local_summary() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    catalog(&state, true);
    let slow = serve_concurrent(|_| async {
        tokio::time::sleep(Duration::from_secs(30)).await;
        Reply::status("408 Request Timeout")
    })
    .await;
    let request = browse_from(&state, APP, BrowseMode::Normal, sources(&slow), None);
    assert!(tokio::time::timeout(Duration::from_millis(500), request)
        .await
        .is_err());
    assert!(slow.hits() > 0);
    let row = browse_detail(&state, APP, BrowseMode::Cached)
        .await
        .unwrap();
    assert_eq!(row.status, BrowseStatus::Uncached);
    assert_eq!(row.description, "目录简介");
}

#[tokio::test]
async fn browse_detail_favorites_fail_closed_and_survive_catalog_removal_without_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    catalog(&state, true);
    let social = SocialFacade {
        state: state.clone(),
    };
    assert!(social.toggle_favorite(APP).unwrap());
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("PRAGMA query_only = ON")
        .unwrap();
    assert!(social.toggle_favorite(APP).is_err());
    assert!(social.toggle_favorite("other/repo").is_err());
    assert_eq!(social.get_favorites().unwrap(), [APP]);
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("PRAGMA query_only = OFF")
        .unwrap();
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[], None)
        .unwrap();
    for n in 0..yezi_model::deeplink::MAX_COLLECTION_APPS {
        assert!(social.toggle_favorite(&format!("other/repo-{n}")).unwrap());
    }
    let rows = social.favorite_apps().await.unwrap();
    assert_eq!(rows.len(), yezi_model::deeplink::MAX_COLLECTION_APPS + 1);
    assert_eq!(
        rows.iter()
            .map(|row| row.core.id.clone())
            .collect::<Vec<_>>(),
        social.get_favorites().unwrap()
    );
    assert!(!social.toggle_favorite(APP).unwrap());
}

fn device(abis: &[&str]) -> AndroidDevice {
    AndroidDevice {
        system_version: "16".into(),
        abis: abis.iter().map(|s| s.to_string()).collect(),
    }
}

#[tokio::test]
async fn apk_live_cache_and_refresh_bind_the_same_evidence_without_exposing_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let first = state(&dir);
    catalog(&first, true);
    let names = [
        "Tool-foss-arm64.apk",
        "Tool-play-arm64.apk",
        "Tool-universal.apk",
        "Tool.apk",
        "Tool.aab",
        "split_config.arm64_v8a.apk",
        "Tool-debug.apk",
        "Tool-Setup.exe",
        "feature-master.apk",
        "feature-arm64_v8a.apk",
    ];
    let api = serve(move |raw| {
        if raw.starts_with("GET /repos/builds/release/releases/latest ") {
            let assets = names.iter().enumerate().map(|(i,name)| json!({
                "id": 101+i, "node_id":format!("RA_{i}"), "name": name, "size": if *name == "feature-master.apk" { 1000 } else { 45_000_000 },
                "digest":format!("sha256:{}", "b".repeat(64)),
                "browser_download_url": format!("https://github.com/builds/release/releases/download/v2/{name}")
            })).collect::<Vec<_>>();
            return Reply::ok(json!({
                "id": 7, "tag_name": "v2", "body": "说明", "assets": assets,
                "published_at":"2026-09-03T01:20:00+08:00"
            }).to_string()).header("etag", "fixture");
        }
        if raw.starts_with("GET /repos/acme/tool ") {
            return Reply::ok(r#"{"stargazers_count":12,"private":false}"#);
        }
        Reply::ok("# Source")
    }).await;
    let arm = || Some(device(&["arm64-v8a"]));
    let live = browse_from(&first, APP, BrowseMode::Normal, sources(&api), arm())
        .await
        .unwrap();
    let wire = serde_json::to_string(&live).unwrap();
    for private in ["download", "RA_0", &"b".repeat(64), "release_target"] {
        assert!(!wire.contains(private));
    }
    let apk = live.apk.unwrap();
    assert!(!apk.incomplete);
    assert_eq!(apk.recommended, None);
    assert_eq!(apk.candidates.len(), 4);
    assert!(apk.candidates[3].abi.is_none());
    assert!(apk.package_name.is_none());
    assert_eq!(
        apk.excluded.iter().map(|f| f.reason).collect::<Vec<_>>(),
        ["not_apk", "debug", "bundle", "split", "split", "split"]
    );
    let old_key = &apk.candidates[1].key;
    let (name, target) = apk.selection(old_key).unwrap();
    assert_eq!(name, "Tool-play-arm64.apk");
    assert_eq!(
        (&*target.app_id, &*target.repo, &*target.tag, &*target.id),
        (APP, "builds/release", "v2", "7")
    );
    assert_eq!(target.digests[name], "b".repeat(64));
    assert_eq!(target.candidates.as_ref().unwrap()[name], "RA_1");
    assert!(target.assets.as_ref().unwrap().contains_key(name));
    assert!(Arc::ptr_eq(
        target,
        apk.selection(&apk.candidates[0].key).unwrap().1
    ));
    let hits = api.hits();
    drop(first);

    let reopened = state(&dir);
    let detail = DetailFacade {
        state: reopened.clone(),
    };
    let cached = detail
        .browse_android_detail(APP, BrowseMode::Cached, arm())
        .await
        .unwrap()
        .apk
        .unwrap();
    assert_eq!(json!(cached), json!(apk));
    assert_eq!(cached.selection(old_key), apk.selection(old_key));
    assert_eq!(api.hits(), hits);
    for device in [Some(device(&["x86_64"])), None] {
        let choices = detail
            .browse_android_detail(APP, BrowseMode::Cached, device)
            .await
            .unwrap()
            .apk
            .unwrap();
        assert_eq!(
            choices
                .selection(choices.recommended.as_ref().unwrap())
                .unwrap()
                .0,
            "Tool-universal.apk"
        );
        assert!(choices.selection(old_key).is_none());
        assert!(choices.selection(&apk.candidates[2].key).is_none());
    }
    let fresh = browse_from(&reopened, APP, BrowseMode::Refresh, sources(&api), arm())
        .await
        .unwrap();
    assert_eq!(json!(fresh.apk), json!(apk));
    assert!(api.hits() > hits);
    assert!(api
        .requests()
        .iter()
        .all(|r| !r.contains("releases/download/")));
    let replaced = server(Some("Tool-play-arm64.apk")).await;
    let changed = browse_from(
        &reopened,
        APP,
        BrowseMode::Refresh,
        sources(&replaced),
        arm(),
    )
    .await
    .unwrap();
    let next = changed.apk.unwrap();
    assert!(next.selection(old_key).is_none());
    assert!(next.recommended.is_some());
    catalog(&reopened, false);
    let moved = detail
        .browse_android_detail(APP, BrowseMode::Cached, arm())
        .await
        .unwrap();
    assert_eq!(moved.release_repo, APP);
    assert!(moved.apk.is_none());
}

#[tokio::test]
async fn apk_same_name_cannot_transfer_selection_between_projects_releases_assets_or_devices() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    catalog(&state, true);
    let api = server(Some("Tool-arm64.apk")).await;
    let repo = "builds/release";
    let live = browse_from(
        &state,
        APP,
        BrowseMode::Normal,
        sources(&api),
        Some(device(&["arm64-v8a"])),
    )
    .await
    .unwrap();
    let key = live.apk.unwrap().recommended.unwrap();
    let detail = state
        .db()
        .unwrap()
        .get_app_detail(APP, None)
        .unwrap()
        .unwrap();
    let project = |d: &crate::models::AppDetail| {
        apk::project(&state, APP, repo, d, device(&["arm64-v8a"])).unwrap()
    };
    assert!(project(&detail).selection(&key).is_some());
    let mut legacy = detail.clone();
    legacy.releases[0].arch = "x86".into();
    legacy.releases[0].recommended = false;
    assert!(project(&legacy).selection(&key).is_some());
    let changed_release = |mutate: fn(&mut crate::models::AppDetail)| {
        let mut row = detail.clone();
        mutate(&mut row);
        let next = project(&row);
        assert!(next.selection(&key).is_none());
        next
    };
    let incomplete = |mutate| {
        let next = changed_release(mutate);
        assert!(next.incomplete && next.candidates.is_empty());
    };
    incomplete(|d| d.core.id = "other/tool".into());
    incomplete(|d| d.release.as_mut().unwrap().repo = "other/tool".into());
    incomplete(|d| d.core.latest_version = "v3".into());
    incomplete(|d| d.releases[0].upstream_id = Some("23".into()));
    incomplete(|d| d.releases[0].upstream_id = None);
    incomplete(|d| d.release.as_mut().unwrap().asset_ids.clear());
    incomplete(|d| {
        d.releases.clear();
        let record = d.release.as_mut().unwrap();
        record.asset_count = None;
        record.asset_ids.clear();
    });
    incomplete(|d| d.is_stale = Some(true));
    incomplete(|d| {
        d.release
            .as_mut()
            .unwrap()
            .asset_ids
            .insert("Tool-store-arm64.apk".into(), "23".into());
    });
    incomplete(|d| {
        d.releases[0].download_url = d.releases[0].download_url.replace("builds/release", APP)
    });
    incomplete(|d| d.releases[0].download_url = d.releases[0].download_url.replace("v2", "v1"));
    incomplete(|d| d.releases[0].download_url.push_str("?other"));
    assert!(!changed_release(|d| d.release.as_mut().unwrap().id = Some("8".into())).incomplete);
    assert!(!changed_release(|d| d.releases[0].size_bytes += 1).incomplete);
    assert!(!changed_release(|d| d.releases[0].sha256 = Some("a".repeat(64))).incomplete);
    for changed in [
        device(&["arm64-v8a", "x86"]),
        AndroidDevice {
            system_version: "15".into(),
            ..device(&["arm64-v8a"])
        },
    ] {
        let next = apk::project(&state, APP, repo, &detail, changed).unwrap();
        assert!(next.recommended.is_some() && next.selection(&key).is_none());
    }
}

#[tokio::test]
async fn apk_unlisted_project_keeps_browsing_without_an_install_mapping() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    let api = server(Some("Tool.apk")).await;
    let row = browse_from(
        &state,
        "builds/release",
        BrowseMode::Normal,
        sources(&api),
        Some(device(&["arm64-v8a"])),
    )
    .await
    .unwrap();
    let apk = row.apk.unwrap();
    assert!(apk.package_name.is_none() && apk.recommended.is_none());
    assert_eq!(apk.candidates.len(), 1);
    assert_eq!(apk.candidates[0].abi, None);
}

#[tokio::test]
async fn apk_keys_follow_the_official_mapping_even_with_an_unchanged_release() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    let publish = |name: &str| {
        let mut item = sample_item(APP);
        item.release_repo = Some("builds/release".into());
        item.platforms.push("android".into());
        item.identifiers.insert("android".into(), vec![name.into()]);
        state
            .catalog
            .apply_remote_manifest(&state.db().unwrap(), &[item], None)
            .unwrap();
    };
    let first = "org.example.first";
    publish(first);
    let api = server(Some("org.misleading.universal.apk")).await;
    let live = browse_from(
        &state,
        APP,
        BrowseMode::Normal,
        sources(&api),
        Some(device(&["x86_64"])),
    )
    .await
    .unwrap()
    .apk
    .unwrap();
    assert_eq!(live.package_name.as_deref(), Some(first));
    let key = live.recommended.unwrap();
    publish("org.example.second");
    let new = browse_android_detail(&state, APP, BrowseMode::Cached, Some(device(&["x86_64"])))
        .await
        .unwrap()
        .apk
        .unwrap();
    assert!(new.selection(&key).is_none());
    assert_eq!(new.package_name.as_deref(), Some("org.example.second"));
    assert!(new.recommended.is_some());
    assert_route_mapping(&state, &new).await;
    catalog(&state, true);
    let removed = browse_android_detail(&state, APP, BrowseMode::Cached, Some(device(&["x86_64"])))
        .await
        .unwrap()
        .apk
        .unwrap();
    assert!(removed.package_name.is_none());
    assert!(removed
        .selection(new.recommended.as_ref().unwrap())
        .is_none());
    assert_route_mapping(&state, &removed).await;
}

async fn assert_route_mapping(state: &AppState, expected: &ApkChoices) {
    use yezi_model::deeplink::{DeepLinkAction, DeepLinkParser};
    let feed = json!({"version":1,"items":[{"id":APP,"description":"包名 org.misleading",
        "maker_note":"org.misleading","discussion_repo":"fixture/forum","discussion_number":1}]})
    .to_string();
    state
        .db()
        .unwrap()
        .save_launchpad_feed_cache("https://example.invalid/feed", &feed)
        .unwrap();
    let manifest = yezi_model::launchpad_models::parse_manifest(&feed).unwrap();
    let mut ids = vec![manifest.items[0].id.clone()];
    for url in [
        "yezi://app/Acme/Tool",
        "yezi://launchpad/Acme/Tool",
        "yezi://install/Acme/Tool",
        "yezi://collection?ids=Acme/Tool&note=org.misleading",
    ] {
        match DeepLinkParser::parse(url).unwrap() {
            DeepLinkAction::AppDetail { app_id }
            | DeepLinkAction::LaunchpadApp { app_id }
            | DeepLinkAction::InstallApp { app_id } => ids.push(app_id),
            DeepLinkAction::Collection { app_ids, .. } => {
                assert_eq!(app_ids, [APP]);
                ids.extend(app_ids);
            }
            _ => panic!("expected project link"),
        }
    }
    for id in ids {
        let row = browse_android_detail(state, &id, BrowseMode::Cached, Some(device(&["x86_64"])))
            .await
            .unwrap();
        assert_eq!(row.app_id, APP);
        assert_eq!(row.release_repo, "builds/release");
        assert_eq!(json!(row.apk.unwrap()), json!(expected));
    }
}

#[tokio::test]
async fn apk_late_release_from_previous_repo_cannot_restore_a_choice() {
    use tokio::sync::Notify;
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    catalog(&state, true);
    let started = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    let api = serve_concurrent({
        let started = started.clone();
        let resume = resume.clone();
        move |raw| {
            let started = started.clone();
            let resume = resume.clone();
            async move {
                if raw.starts_with("GET /repos/builds/release/releases/latest ") {
                    started.notify_one();
                    resume.notified().await;
                    return Reply::ok(json!({
                        "id":7,"tag_name":"v2","assets":[{"id":22,"name":"Tool-universal.apk","size":45000000,
                        "browser_download_url":"https://github.com/builds/release/releases/download/v2/Tool-universal.apk"}]
                    }).to_string());
                }
                Reply::ok("{}")
            }
        }
    }).await;
    let request = browse_from(
        &state,
        APP,
        BrowseMode::Refresh,
        sources(&api),
        Some(device(&["x86_64"])),
    );
    let switch = async {
        started.notified().await;
        catalog(&state, false);
        resume.notify_one();
    };
    let (returned, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(request, switch)
    })
    .await
    .unwrap();
    if let Ok(row) = returned {
        assert_eq!(row.release_repo, APP);
        assert!(row.apk.is_none_or(|apk| apk.candidates.is_empty()));
    }
    let local = browse_android_detail(&state, APP, BrowseMode::Cached, None)
        .await
        .unwrap();
    assert_eq!(local.release_repo, APP);
    assert!(local.apk.is_none());
}

#[tokio::test]
async fn apk_ambiguous_inventory_is_not_an_empty_release() {
    for count in [0, 2] {
        let dir = tempfile::tempdir().unwrap();
        let first = state(&dir);
        catalog(&first, true);
        let api = serve(move |raw| {
            if raw.starts_with("GET /repos/builds/release/releases/latest ") {
                let assets = (0..count).map(|i| json!({
                    "id": i+1, "name":"Tool-arm64.apk","size":45000000,
                    "browser_download_url":"https://github.com/builds/release/releases/download/v2/Tool-arm64.apk"
                })).collect::<Vec<_>>();
                return Reply::ok(json!({"id":7,"tag_name":"v2","assets":assets}).to_string());
            }
            Reply::ok("{}")
        }).await;
        let live = browse_from(
            &first,
            APP,
            BrowseMode::Refresh,
            sources(&api),
            Some(device(&["arm64-v8a"])),
        )
        .await
        .unwrap();
        drop(first);
        let reopened = state(&dir);
        let cached = browse_android_detail(&reopened, APP, BrowseMode::Cached, None)
            .await
            .unwrap();
        for row in [live, cached] {
            let apk = row.apk.unwrap();
            assert_eq!(apk.incomplete, count != 0);
            assert!(apk.candidates.is_empty());
            assert_eq!(row.has_apk, (count == 0).then_some(false));
        }
    }
}

#[cfg(yezi_desktop)]
#[tokio::test]
async fn apk_sidecar_binds_the_device_choice_independently_of_process_architecture() {
    use crate::installer_e2e_tests::CHECKSUM_HOST_FIXTURE;
    use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    catalog(&state, true);
    let manifest = serve(|_| Reply::ok("c".repeat(64))).await;
    let endpoint = format!("{}/com.example.app.arm64-v8a.apk.sha256", manifest.base);
    let api = serve(move |raw| {
        if raw.starts_with("GET /repos/builds/release/releases/latest ") {
            return Reply::ok(json!({"id":7,"tag_name":"v2","assets":[
                {"id":1,"name":"com.example.app.arm64-v8a.apk","size":45000000,
                 "browser_download_url":"https://github.com/builds/release/releases/download/v2/com.example.app.arm64-v8a.apk"},
                {"id":2,"name":"com.example.app.arm64-v8a.apk.sha256","size":64,"browser_download_url":endpoint}
            ]}).to_string());
        }
        Reply::ok("{}")
    }).await;
    let host = TargetHost::new(DetectedOs::Android, DetectedArch::X86_64);
    for mode in [BrowseMode::Refresh, BrowseMode::Cached] {
        let apk = CHECKSUM_HOST_FIXTURE
            .scope(
                host,
                browse_from(
                    &state,
                    APP,
                    mode,
                    sources(&api),
                    Some(device(&["arm64-v8a"])),
                ),
            )
            .await
            .unwrap()
            .apk
            .unwrap();
        assert_eq!(manifest.hits(), 1);
        let (name, target) = apk.selection(apk.recommended.as_ref().unwrap()).unwrap();
        assert_eq!(target.digests[name], "c".repeat(64));
    }
}

#[cfg(yezi_desktop)]
#[tokio::test]
async fn apk_checksum_budget_and_choice_keys_are_stable_across_release_order() {
    use crate::installer_e2e_tests::CHECKSUM_HOST_FIXTURE;
    use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
    let checks = serve(|_| Reply::ok("d".repeat(64))).await;
    let mut assets = Vec::new();
    for i in 0..9 {
        let name = format!("Tool-{i}-arm64.apk");
        assets.push(json!({"id": i+1, "name": name, "size": 45000000,
            "browser_download_url":format!("https://github.com/builds/release/releases/download/v2/{name}")}));
        assets.push(
            json!({"id": i+11,"name": format!("{name}.sha256"),"size":64,
            "browser_download_url":format!("{}/{name}.sha256",checks.base)}),
        );
    }
    let mut results = Vec::new();
    for _ in 0..2 {
        assets.reverse();
        let response = json!({"id":7,"tag_name":"v2","assets":assets}).to_string();
        let api = serve(move |raw| {
            if raw.starts_with("GET /repos/builds/release/releases/latest ") {
                return Reply::ok(response.clone());
            }
            Reply::ok("{}")
        })
        .await;
        let dir = tempfile::tempdir().unwrap();
        let state = state(&dir);
        catalog(&state, true);
        let apk = CHECKSUM_HOST_FIXTURE
            .scope(
                TargetHost::new(DetectedOs::Android, DetectedArch::X86_64),
                browse_from(
                    &state,
                    APP,
                    BrowseMode::Refresh,
                    sources(&api),
                    Some(device(&["arm64-v8a"])),
                ),
            )
            .await
            .unwrap()
            .apk
            .unwrap();
        assert_eq!(apk.candidates.len(), 9);
        assert_eq!(
            apk.selection(&apk.candidates[0].key)
                .unwrap()
                .1
                .digests
                .len(),
            8
        );
        results.push(json!(apk));
    }
    assert_eq!(checks.hits(), 16);
    assert_eq!(results[0]["revision"], results[1]["revision"]);
    assert_eq!(results[0], results[1]);
}

#[tokio::test]
async fn apk_filtered_split_is_not_reported_as_no_apk() {
    let dir = tempfile::tempdir().unwrap();
    let state = state(&dir);
    catalog(&state, true);
    let api = serve(|raw| {
        if raw.starts_with("GET /repos/builds/release/releases/latest ") {
            return Reply::ok(json!({"id":7,"tag_name":"v2","assets":[
                {"id":1,"name":"feature-master.apk","size":1000,
                 "browser_download_url":"https://github.com/builds/release/releases/download/v2/feature-master.apk"}
            ]}).to_string());
        }
        Reply::ok("{}")
    }).await;
    for mode in [BrowseMode::Normal, BrowseMode::Cached] {
        let row = browse_from(
            &state,
            APP,
            mode,
            sources(&api),
            Some(device(&["arm64-v8a"])),
        )
        .await
        .unwrap();
        assert_eq!(row.has_apk, Some(true));
        let apk = row.apk.unwrap();
        assert!(apk.candidates.is_empty() && !apk.incomplete);
        assert_eq!(apk.excluded[0].reason, "split");
    }
}

fn inventory_release(tag: &str) -> serde_json::Value {
    let asset = |id: u64, name: &str, size: u64, digest: Option<String>| {
        json!({"id":id, "name":name, "size":size, "digest":digest,
            "browser_download_url": format!("https://github.com/builds/release/releases/download/{tag}/{name}")})
    };
    json!({
        "id": 7, "tag_name": tag, "body": "说明", "published_at":"2026-09-03T01:20:00+08:00",
        "html_url":format!("https://github.com/builds/release/releases/tag/{tag}"),
        "assets": [
            asset(1, "Tool-arm64-v8a.apk", 45_000_000, Some(format!("sha256:{}", "a".repeat(64)))),
            asset(2, "Tool.apks", 60_000_000, None),
            asset(3, "Tool-x64-Setup.exe", 50_000_000, None),
            asset(4, "Tool.ipa", 30_000_000, None),
            asset(5, "notes-archive.tar.gz", 1_000, None),
            asset(6, "SHA256SUMS", 300, None),
        ]
    })
}

#[tokio::test]
async fn files_list_every_format_without_a_device_and_never_expose_addresses() {
    let dir = tempfile::tempdir().unwrap();
    let app = state(&dir);
    catalog(&app, true);
    let api = serve(|raw| {
        if raw.starts_with("GET /repos/builds/release/releases/latest ") {
            return Reply::ok(inventory_release("v2").to_string()).header("etag", "one");
        }
        Reply::ok("{}")
    })
    .await;
    let uncached = browse_from(&app, APP, BrowseMode::Cached, sources(&api), None)
        .await
        .unwrap();
    assert!(uncached.files.is_none());
    let project = uncached.project.unwrap();
    assert_eq!(
        (project.owner.as_str(), project.repo.as_str()),
        ("acme", "tool")
    );
    assert!(project.cataloged);

    let live = browse_from(&app, APP, BrowseMode::Normal, sources(&api), None)
        .await
        .unwrap();
    let wire = serde_json::to_string(&live).unwrap();
    assert!(!wire.contains("releases/download") && !wire.contains(&"a".repeat(64)));
    let files = live.files.unwrap();
    assert!(!files.incomplete);
    let rows: Vec<_> = files
        .files
        .iter()
        .map(|f| (f.name.as_str(), f.platform, f.digest))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "Tool-arm64-v8a.apk",
                Some("android"),
                DigestBasis::Published
            ),
            ("Tool.apks", Some("android"), DigestBasis::Manifest),
            ("Tool.ipa", Some("ios"), DigestBasis::Manifest),
            ("Tool-x64-Setup.exe", Some("windows"), DigestBasis::Manifest),
            ("notes-archive.tar.gz", None, DigestBasis::Manifest),
        ]
    );
    let mut keys: Vec<_> = files.files.iter().map(|f| f.key.clone().unwrap()).collect();
    assert_eq!(files.files[0].arch.as_deref(), Some("aarch64"));

    // 构建资产重传后只有该文件的键改变，旧键不再指向任何文件。
    let moved = serve(|raw| {
        if raw.starts_with("GET /repos/builds/release/releases/latest ") {
            let mut body = inventory_release("v2");
            body["assets"][1]["id"] = json!(22);
            return Reply::ok(body.to_string()).header("etag", "two");
        }
        Reply::ok("{}")
    })
    .await;
    let after = browse_from(&app, APP, BrowseMode::Refresh, sources(&moved), None)
        .await
        .unwrap()
        .files
        .unwrap();
    let next: Vec<_> = after.files.iter().map(|f| f.key.clone().unwrap()).collect();
    assert_ne!(keys[1], next[1]);
    keys.remove(1);
    assert!(keys.iter().all(|key| next.contains(key)));

    // 原始响应丢失时仍列出名称，但要求刷新后才能下载。
    app.db()
        .unwrap()
        .conn()
        .execute("DELETE FROM api_etag_cache", [])
        .unwrap();
    let partial = browse_from(&app, APP, BrowseMode::Cached, sources(&moved), None)
        .await
        .unwrap()
        .files
        .unwrap();
    assert!(partial.incomplete);
    assert!(partial.files.iter().any(|f| f.name == "Tool.ipa"));
    assert!(partial.files.iter().all(|f| f.key.is_none()));
    assert!(partial.moved_to.is_none());
}

#[tokio::test]
async fn files_of_a_transferred_repository_name_its_new_home_and_stay_locked() {
    let dir = tempfile::tempdir().unwrap();
    let app = state(&dir);
    catalog(&app, true);
    let transferred = |stray: bool| {
        let mut body = inventory_release("v2")
            .to_string()
            .replace("github.com/builds/release/", "github.com/new-home/tool/");
        if stray {
            body = body.replacen(
                "new-home/tool/releases/download",
                "other/tool/releases/download",
                1,
            );
        }
        body
    };
    for (stray, expected) in [(false, Some("new-home/tool")), (true, None)] {
        let body = transferred(stray);
        let api = serve(move |raw| {
            if raw.starts_with("GET /repos/builds/release/releases/latest ") {
                return Reply::ok(body.clone()).header("etag", if stray { "b" } else { "a" });
            }
            Reply::ok("{}")
        })
        .await;
        let detail = browse_from(&app, APP, BrowseMode::Refresh, sources(&api), None)
            .await
            .unwrap();
        let files = detail.files.unwrap();
        assert_eq!(files.moved_to.as_deref(), expected);
        assert!(files.incomplete);
        assert!(!files.files.is_empty() && files.files.iter().all(|f| f.key.is_none()));
    }
}

#[tokio::test]
async fn readme_reads_the_local_copy_first_and_explains_why_it_was_not_updated() {
    use crate::FetchErrorKind;
    const BUDGET: Duration = Duration::from_secs(10);
    let dir = tempfile::tempdir().unwrap();
    let app = state(&dir);
    catalog(&app, false);
    let api = serve(|raw| {
        if raw.starts_with("GET /repos/acme/tool/contents?") {
            return Reply::ok(
                json!([{"name":"README.md","path":"README.md","type":"file"},
                    {"name":"README.zh-CN.md","path":"README.zh-CN.md","type":"file"}])
                .to_string(),
            );
        }
        if raw.starts_with("GET /repos/acme/tool/contents/README.zh-CN.md") {
            return Reply::ok("# 中文");
        }
        if raw.starts_with("GET /repos/acme/tool/contents/README.md") {
            return Reply::ok("# English");
        }
        if raw.starts_with("GET /repos/acme/tool/releases/latest ") {
            return Reply::ok(r#"{"id":8,"tag_name":"v3","assets":[]}"#);
        }
        Reply::ok("{}")
    })
    .await;
    async fn read(app: &AppState, mode: BrowseMode, api: &TestServer) -> AppResult<ReadmePage> {
        readme::read_from(app, "Acme/Tool", mode, BUDGET, sources(api)).await
    }
    let cold = read(&app, BrowseMode::Cached, &api).await.unwrap();
    assert!(cold.variants.is_empty() && cold.failure.is_none() && cold.unchecked);
    assert_eq!(api.hits(), 0);

    browse_from(&app, APP, BrowseMode::Normal, sources(&api), None)
        .await
        .unwrap();
    let live = read(&app, BrowseMode::Normal, &api).await.unwrap();
    let langs = |page: &ReadmePage| -> Vec<String> {
        page.variants.iter().map(|v| v.lang.clone()).collect()
    };
    assert_eq!(live.app_id, APP);
    assert_eq!(langs(&live), ["zh-CN", "en-US"]);
    assert!(live.failure.is_none() && !live.unchecked && live.kept.is_empty());

    for (status, limited) in [
        ("500 Internal Server Error", false),
        ("429 Too Many Requests", true),
    ] {
        let down = serve(move |_| Reply::status(status)).await;
        let kept = read(&app, BrowseMode::Refresh, &down).await.unwrap();
        assert_eq!(langs(&kept), ["zh-CN", "en-US"]);
        // 每种语言都说明是本机正文，并保留各自的读取时间。
        assert_eq!(kept.kept, ["zh-CN", "en-US"]);
        assert!(kept.variants.iter().all(|row| row.read_at.is_some()));
        assert_eq!(
            kept.failure,
            Some(if limited {
                FetchErrorKind::RateLimited
            } else {
                FetchErrorKind::Unavailable
            })
        );
    }
    let offline = read(&app, BrowseMode::Cached, &api).await.unwrap();
    assert_eq!(langs(&offline), ["zh-CN", "en-US"]);

    let slow = readme::read_from(
        &app,
        APP,
        BrowseMode::Refresh,
        Duration::ZERO,
        sources(&api),
    )
    .await
    .unwrap();
    assert_eq!(slow.failure, Some(FetchErrorKind::Timeout));
    assert_eq!(langs(&slow), ["zh-CN", "en-US"]);
    assert!(read(&app, BrowseMode::Cached, &api).await.is_ok());
    assert!(
        readme::read_from(&app, "bad\nid", BrowseMode::Cached, BUDGET, sources(&api))
            .await
            .is_err()
    );
}

/// 各种拒绝方式及应当得到的原因。二级限流可能只在正文说明。
fn refusals() -> [(Reply, crate::FetchErrorKind); 5] {
    use crate::FetchErrorKind::{RateLimited, Unavailable};
    let secondary = r#"{"message":"You have exceeded a secondary rate limit."}"#;
    [
        (Reply::status("500 Internal Server Error"), Unavailable),
        (Reply::status("403 Forbidden").body("blocked"), Unavailable),
        (Reply::status("429 Too Many Requests"), RateLimited),
        (
            Reply::status("403 Forbidden").header("x-ratelimit-remaining", "0"),
            RateLimited,
        ),
        (Reply::status("403 Forbidden").body(secondary), RateLimited),
    ]
}

#[tokio::test]
async fn a_failed_detail_says_why_with_and_without_a_local_copy() {
    use crate::FetchErrorKind;
    async fn read(app: &AppState, api: &TestServer) -> AppResult<BrowseDetail> {
        browse_from(app, APP, BrowseMode::Refresh, sources(api), None).await
    }
    for (reply, kind) in refusals() {
        let dir = tempfile::tempdir().unwrap();
        let app = state(&dir);
        catalog(&app, true);
        let down = serve(move |_| reply.clone()).await;
        let refused = read(&app, &down).await.unwrap_err();
        assert_eq!(refused.fetch_kind(), Some(kind));

        let api = server(Some("Tool.apk")).await;
        assert_eq!(read(&app, &api).await.unwrap().failure, None);
        let kept = read(&app, &down).await.unwrap();
        assert!(kept.is_stale && kept.cached_at.is_some());
        assert_eq!(kept.version.as_deref(), Some("v2"));
        assert_eq!(kept.failure, Some(kind));
    }
    // 连接不上与被拒绝是两种原因。
    let dir = tempfile::tempdir().unwrap();
    let app = state(&dir);
    catalog(&app, true);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let base = format!("http://{port}");
    let gone = DetailSources {
        github_api_base: Some(&base),
        forge: None,
    };
    let refused = browse_from(&app, APP, BrowseMode::Normal, gone, None).await;
    assert_eq!(
        refused.unwrap_err().fetch_kind(),
        Some(FetchErrorKind::Network)
    );
}

#[tokio::test]
async fn a_readme_read_in_part_is_never_kept_as_the_whole_text() {
    const BUDGET: Duration = Duration::from_secs(10);
    for (reply, kind) in refusals() {
        let dir = tempfile::tempdir().unwrap();
        let app = state(&dir);
        catalog(&app, false);
        let broken = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let down = broken.clone();
        let api = serve(move |raw| {
            if raw.starts_with("GET /repos/acme/tool/contents?") {
                return Reply::ok(
                    json!([{"name":"README.md","path":"README.md","type":"file"},
                        {"name":"README.zh-CN.md","path":"README.zh-CN.md","type":"file"}])
                    .to_string(),
                );
            }
            if raw.starts_with("GET /repos/acme/tool/contents/README.zh-CN.md") {
                return if down.load(std::sync::atomic::Ordering::SeqCst) {
                    reply.clone()
                } else {
                    Reply::ok("# 中文")
                };
            }
            if raw.starts_with("GET /repos/acme/tool/contents/README.md") {
                return Reply::ok("# English");
            }
            if raw.starts_with("GET /repos/acme/tool/releases/latest ") {
                return Reply::ok(r#"{"id":8,"tag_name":"v3","assets":[]}"#);
            }
            Reply::ok("{}")
        })
        .await;
        browse_from(&app, APP, BrowseMode::Normal, sources(&api), None)
            .await
            .unwrap();
        let read = |mode| readme::read_from(&app, APP, mode, BUDGET, sources(&api));
        for _ in 0..2 {
            // 有效期内再次打开仍会补读，并说明缺少的原因。
            let part = read(BrowseMode::Normal).await.unwrap();
            assert_eq!(part.variants.len(), 1);
            assert_eq!(part.variants[0].lang, "en-US");
            assert_eq!(part.failure, Some(kind));
            assert!(part.kept.is_empty(), "the text just read is current");
        }
        broken.store(false, std::sync::atomic::Ordering::SeqCst);
        let whole = read(BrowseMode::Normal).await.unwrap();
        assert_eq!(whole.variants.len(), 2);
        assert!(whole.failure.is_none());
        // 之后只有一种语言读不到时，另一种语言标为本机正文。
        broken.store(true, std::sync::atomic::Ordering::SeqCst);
        let mixed = read(BrowseMode::Refresh).await.unwrap();
        assert_eq!(mixed.variants.len(), 2);
        assert_eq!(mixed.kept, ["zh-CN"]);
    }
}

#[tokio::test]
async fn list_rows_and_the_detail_page_agree_on_what_can_be_done() {
    for (asset, action) in [
        (Some("Tool.apk"), Some(BrowseAction::Apk)),
        (Some("Tool-Setup.exe"), Some(BrowseAction::Export)),
        (None, None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let app = state(&dir);
        catalog(&app, true);
        let api = server(asset).await;
        let abis = || Some(device(&["arm64-v8a"]));
        let rows = |device| cached_actions(app.clone(), vec![APP.into(), "bad id".into()], device);
        assert_eq!(
            rows(abis()).await.unwrap(),
            [None, None],
            "nothing read yet"
        );
        let row = browse_from(&app, APP, BrowseMode::Normal, sources(&api), abis())
            .await
            .unwrap();
        assert_eq!(row.action, action);
        let hits = api.hits();
        assert_eq!(rows(abis()).await.unwrap(), [action, None]);
        assert_eq!(api.hits(), hits);
        // 独立发布仓只是不能证明公开，仍按公共下载处理。
        {
            let db = app.db().unwrap();
            let mut detail = db.get_app_detail(APP, None).unwrap().unwrap();
            detail.is_private = true;
            db.save_app_detail(APP, &detail).unwrap();
        }
        assert_eq!(rows(abis()).await.unwrap(), [action, None]);
        let kept = browse_from(&app, APP, BrowseMode::Cached, sources(&api), abis())
            .await
            .unwrap();
        assert_eq!(kept.action, action);
        assert!(kept.files.is_none_or(|files| !files.private));
        // 没有设备事实或详情过期时都不下结论。
        assert_eq!(rows(None).await.unwrap(), [None, None]);
        {
            let db = app.db().unwrap();
            let mut detail = db.get_app_detail(APP, None).unwrap().unwrap();
            detail.is_private = false;
            db.save_app_detail(APP, &detail).unwrap();
            db.touch_app_detail(APP, 1).unwrap();
        }
        assert_eq!(rows(abis()).await.unwrap(), [None, None]);
        assert!(cached_actions(app.clone(), vec![APP.into(); 129], abis())
            .await
            .is_err());
    }
}

#[tokio::test]
async fn the_recorded_icon_source_is_read_without_the_network() {
    let dir = tempfile::tempdir().unwrap();
    let app = state(&dir);
    let read = |id: &str| crate::icons::saved_icon_source(&*app, id).unwrap();
    assert!(read("acme/wild").is_none());
    let mut cycle = crate::db::AppIconCycle::new("acme/wild", "acme", "wild");
    cycle.level = 4;
    cycle.l4_url = "https://fixture.invalid/logo.png".into();
    cycle.selected_url = cycle.l4_url.clone();
    app.db().unwrap().upsert_icon_cycle(&cycle).unwrap();
    let saved = read("Acme/Wild").unwrap();
    assert_eq!((saved.level, saved.is_cataloged), (4, false));
    assert_eq!(saved.remote_url, cycle.l4_url);
    assert!(saved.path.is_none());
}

/// 其他托管源没有发布记录，README 也没有读取。
#[tokio::test]
async fn projects_on_other_hosts_offer_their_files_and_never_claim_a_missing_readme() {
    const WILD: &str = "codeberg:acme/tool";
    let dir = tempfile::tempdir().unwrap();
    let app = state(&dir);
    let detail: AppDetail = serde_json::from_value(json!({
        "id":WILD, "name":"Renamed", "owner":"acme", "repo":"tool",
        "forge":"codeberg", "forge_host":"codeberg.org",
        "icon":"", "icon_bg":"", "description":"改过的简介", "stars":0, "forks":0, "license":"",
        "latest_version":"v9", "category":"dev", "category_name":"dev", "is_verified":false,
        "platforms":["linux"], "changelog":"", "readme_markdown":"# tool\n\noriginal words",
        "cached_at":crate::now_secs(),
        "releases":[{"name":"Tool.AppImage", "size_bytes":45000000, "kind":"portable", "os":"linux", "arch":"x64",
            "download_url":"https://codeberg.org/acme/tool/releases/download/v9/Tool.AppImage"}]
    }))
    .unwrap();
    app.db().unwrap().save_app_detail(WILD, &detail).unwrap();
    // 联网读取会一并写下本机的摘要匹配条件，没有它时缓存按过期处理。
    let host = yezi_catalog::CatalogHost::asset_target_host(&*app);
    let guest = |arch| u8::from(host.supports_guest(arch));
    app.db()
        .unwrap()
        .save_etag(
            &format!("yezi:forge-checksum-projection:{WILD}"),
            &format!(
                "v1:{}:{}:{}:{}",
                host.os.as_str(),
                host.arch.as_str(),
                guest(yezi_assets::DetectedArch::X86),
                guest(yezi_assets::DetectedArch::X86_64)
            ),
            "",
            crate::now_secs(),
        )
        .unwrap();
    let abis = || Some(device(&["arm64-v8a"]));
    let page = browse_android_detail(&app, WILD, BrowseMode::Cached, abis())
        .await
        .unwrap();
    assert!(!page.is_stale);
    assert!(page.files.unwrap().files[0].key.is_some());
    assert_eq!(page.action, Some(BrowseAction::Export));
    assert_eq!(
        cached_actions(app.clone(), vec![WILD.into()], abis())
            .await
            .unwrap(),
        [page.action]
    );
    for mode in [BrowseMode::Cached, BrowseMode::Normal, BrowseMode::Refresh] {
        let readme = read_readme(&app, WILD, mode, std::time::Duration::from_secs(1))
            .await
            .unwrap();
        // 占位文字不是仓库的正文，没有读取也不等于没有。
        assert!(readme.unsupported && !readme.unchecked);
        assert!(readme.variants.is_empty() && readme.failure.is_none());
        assert_eq!(readme.host, "codeberg.org");
    }
}
