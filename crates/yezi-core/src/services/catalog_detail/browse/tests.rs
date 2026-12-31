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
    let live = browse_from(&first, APP, BrowseMode::Normal, sources(&api))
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
    let fresh = browse_from(&first, APP, BrowseMode::Normal, sources(&api))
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
    let fallback = browse_from(&second, APP, BrowseMode::Normal, sources(&failed))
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
    let refreshed = browse_from(&second, APP, BrowseMode::Normal, sources(&current))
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
    let live = browse_from(&state, APP, BrowseMode::Normal, sources(&api))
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
        let row = browse_from(&state, APP, BrowseMode::Refresh, sources(&api))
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
        browse_from(&state, APP, BrowseMode::Normal, sources(&denied))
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
    let row = browse_from(&state, APP, BrowseMode::Normal, sources(&api))
        .await
        .unwrap();
    assert_eq!(row.status, BrowseStatus::Empty);
    assert!(row.version.is_none() && row.released_at.is_none() && row.has_apk.is_none());
    let hits = api.hits();
    drop(state);
    let reopened = self::state(&dir);
    for mode in [BrowseMode::Cached, BrowseMode::Normal] {
        let again = browse_from(&reopened, APP, mode, sources(&api))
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
    let request = browse_from(&state, APP, BrowseMode::Normal, sources(&slow));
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
