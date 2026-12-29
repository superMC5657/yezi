//! 广场领域接口测试：清单装载（304 / 镜像 / 快照降级）、本地水合、脉冲同步与讨论写透。

use super::feed::{hydrate_entries, load_launchpad_manifest, snapshot_item};
use super::preflight::resolve_preflight_icon;
use super::pulse::sync_discussions;
use crate::db::Database;
use crate::icons::verify_custom_icon_d8;
use crate::test_support::{dead_addr, serve, Reply};
use std::sync::Mutex;

const MANIFEST: &str = r#"{
  "version": 1,
  "generated_at": "2027-01-15T00:00:00Z",
  "pinned": [],
  "items": [
    {"id": "acme/hyper-term", "name": "HyperTerm", "owner": "acme", "repo": "hyper-term",
     "forge": "github", "forge_host": "github.com", "icon": "data:image/png;base64,AAAA",
     "maker_note": "hi", "launched_at": "2027-01-10T00:00:00Z"},
    {"id": "rustdesk/rustdesk", "name": "RustDesk", "owner": "rustdesk", "repo": "rustdesk",
     "forge": "github", "forge_host": "github.com", "icon": "",
     "maker_note": "remote", "launched_at": "2027-01-09T00:00:00Z"}
  ]
}"#;

const URL_PATH: &str = "/launchpad.json";

fn mem_db() -> Mutex<Database> {
    Mutex::new(Database::open_in_memory().unwrap())
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

fn count(db: &Database, table: &str) -> i64 {
    db.query_scalar_opt(&format!("SELECT COUNT(*) FROM {table}"), [])
        .unwrap()
        .unwrap_or(0)
}

#[tokio::test]
async fn fresh_200_persists_snapshot_and_etag() {
    let server = serve(|_| Reply::ok(MANIFEST).header("ETag", "W/\"v1\"")).await;
    let url = format!("{}{}", server.base, URL_PATH);
    let db = mem_db();
    let load = load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .unwrap();
    assert!(!load.is_stale);
    assert_eq!(load.manifest.items.len(), 2);
    assert_eq!(
        load.manifest.items[0].icon, "",
        "data: icon stripped before persisting"
    );
    let guard = db.lock().unwrap();
    assert_eq!(guard.get_etag(&url).unwrap().as_deref(), Some("W/\"v1\""));
    let (payload, _) = guard.get_launchpad_feed_cache(&url).unwrap().unwrap();
    assert!(!payload.contains("data:image"));
}

#[tokio::test]
async fn invalid_feed_snapshot_skips_validator_and_recovers() {
    let server = serve(|req| {
        if req.to_ascii_lowercase().contains("if-none-match") {
            Reply::status("304 Not Modified")
        } else {
            Reply::ok(MANIFEST).header("ETag", r#""old""#)
        }
    })
    .await;
    let url = format!("{}{}", server.base, URL_PATH);
    let db = mem_db();
    load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .unwrap();
    {
        let d = db.lock().unwrap();
        d.save_launchpad_feed_cache(&url, "{broken").unwrap();
    }
    let load = load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .unwrap();
    assert!(!load.is_stale);
    assert_eq!(server.hits(), 2);
    assert!(!server.requests()[1]
        .to_ascii_lowercase()
        .contains("if-none-match"));
}

#[tokio::test]
async fn not_modified_reuses_snapshot_without_rewriting_payload() {
    let server = serve(|req| {
        if req.to_ascii_lowercase().contains("if-none-match") {
            Reply::status("304 Not Modified")
        } else {
            Reply::ok(MANIFEST).header("ETag", "W/\"v1\"")
        }
    })
    .await;
    let url = format!("{}{}", server.base, URL_PATH);
    let db = mem_db();
    load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .unwrap();
    let before = db
        .lock()
        .unwrap()
        .get_launchpad_feed_cache(&url)
        .unwrap()
        .unwrap()
        .0;

    let load = load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .unwrap();
    assert!(!load.is_stale);
    assert_eq!(load.manifest.items.len(), 2);
    assert_eq!(server.hits(), 2);
    assert!(server.requests()[1]
        .to_ascii_lowercase()
        .contains("if-none-match: w/\"v1\""));
    let after = db
        .lock()
        .unwrap()
        .get_launchpad_feed_cache(&url)
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(before, after);
}

#[tokio::test]
async fn late_feed_cannot_restore_old_project_data_or_touch_another_version() {
    use crate::test_support::serve_concurrent;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::sync::Notify;

    for late in [200, 304, 500] {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let server = serve_concurrent({
            let calls = AtomicUsize::new(0);
            let (started, release) = (started.clone(), release.clone());
            move |req| {
                let call = calls.fetch_add(1, Ordering::SeqCst);
                let (started, release) = (started.clone(), release.clone());
                async move {
                    let original = || {
                        Reply::ok(
                            MANIFEST.replace(r#""maker_note": "hi""#, r#""maker_note": "old""#),
                        )
                        .header("ETag", r#""old""#)
                    };
                    match call {
                        0 => original(),
                        1 => {
                            assert!(req.to_lowercase().contains("if-none-match: \"old\""));
                            started.notify_one();
                            release.notified().await;
                            match late {
                                200 => original(),
                                304 => Reply::status("304 Not Modified"),
                                _ => Reply::status("500 Internal Server Error"),
                            }
                        }
                        2 => {
                            assert!(!req.to_lowercase().contains("if-none-match"));
                            Reply::ok(MANIFEST).header("ETag", r#""withdrawn""#)
                        }
                        _ => Reply::status("500 Internal Server Error"),
                    }
                }
            }
        })
        .await;
        let other = serve(|_| Reply::ok(MANIFEST).header("ETag", r#""independent""#)).await;
        let url = format!("{}{}", server.base, URL_PATH);
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("cache.db");
        let db = Mutex::new(Database::open(&path).unwrap());
        let http = client();
        let fetch = |force| load_launchpad_manifest(&db, &http, &url, None, force);
        assert!(fetch(false).await.unwrap().manifest.items[0].maker_note == "old");
        let refresh = async {
            started.notified().await;
            assert!(fetch(true).await.unwrap().manifest.items[0].maker_note == "hi");
            load_launchpad_manifest(&db, &http, &other.base, None, false)
                .await
                .unwrap();
            // 用独立时间戳区分迟到的 304 与同一秒内成功的强刷。
            db.lock().unwrap().conn().execute(
                "UPDATE launchpad_feed_cache SET cached_at = cached_at - 60 WHERE source_url = ?1",
                [&url],
            ).unwrap();
            let accepted = db
                .lock()
                .unwrap()
                .get_launchpad_feed_cache(&url)
                .unwrap()
                .unwrap();
            release.notify_one();
            accepted
        };
        let (old_result, accepted) =
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                tokio::join!(fetch(false), refresh)
            })
            .await
            .expect("another request must be able to finish during HTTP");
        {
            let guard = db.lock().unwrap();
            assert_eq!(
                guard.get_etag(&url).unwrap().as_deref(),
                Some(r#""withdrawn""#)
            );
            assert_eq!(
                guard.get_etag(&other.base).unwrap().as_deref(),
                Some(r#""independent""#)
            );
            assert_eq!(
                guard.get_launchpad_feed_cache(&url).unwrap().unwrap(),
                accepted
            );
            assert!(
                snapshot_item(&guard, &url, "acme/hyper-term")
                    .unwrap()
                    .maker_note
                    == "hi"
            );
        }
        let (_, entries) = super::partition_spotlight_and_recent(&old_result.unwrap().manifest, 0);
        assert!(entries[0].maker_note == "hi", "late {late} reached the UI");
        drop(db);
        let restarted = Mutex::new(Database::open(&path).unwrap());
        let offline = load_launchpad_manifest(&restarted, &http, &url, None, false)
            .await
            .unwrap();
        assert!(offline.is_stale);
        assert!(offline.manifest.items[0].maker_note == "hi");
    }
}

#[tokio::test]
async fn separate_account_and_catalog_flights_share_feed_write_order() {
    use super::feed::load_feed_from;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use tokio::sync::Notify;

    for switch_account in [true, false] {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let server = crate::test_support::serve_concurrent({
            let first = AtomicBool::new(true);
            let (started, release) = (started.clone(), release.clone());
            move |req| {
                let earlier = first.swap(false, Ordering::SeqCst);
                let (started, release) = (started.clone(), release.clone());
                async move {
                    assert!(!req.to_lowercase().contains("authorization:"));
                    if earlier {
                        started.notify_one();
                        release.notified().await;
                        Reply::ok(
                            MANIFEST.replace(r#""maker_note": "hi""#, r#""maker_note": "old""#),
                        )
                    } else {
                        Reply::ok(MANIFEST).header("ETag", r#""new""#)
                    }
                }
            }
        })
        .await;
        let host = crate::TestCatalogHost::test_with(
            Database::open_in_memory().unwrap(),
            crate::github::CatalogService::new_empty(),
        );
        let http = client();
        let fetch = || load_feed_from(&host, &http, &server.base, None, false);
        let next = async {
            started.notified().await;
            if switch_account {
                *host.github_token.lock().unwrap() = Some("fixture".to_owned());
                host.signals.replace_oauth_session(Some("fixture"));
            } else {
                host.catalog.update_items(Vec::new());
            }
            let newer = fetch().await.unwrap();
            assert!(newer.items[0].maker_note == "hi");
            release.notify_one();
        };
        let (old, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(fetch(), next)
        })
        .await
        .unwrap();
        if switch_account {
            assert!(old.is_err(), "the old session cannot publish viewer state");
        } else {
            assert!(old.unwrap().items[0].maker_note == "hi");
        }
        let guard = host.db.lock().unwrap();
        assert_eq!(
            guard.get_etag(&server.base).unwrap().as_deref(),
            Some(r#""new""#)
        );
        assert!(
            snapshot_item(&guard, &server.base, "acme/hyper-term")
                .unwrap()
                .maker_note
                == "hi"
        );
    }
}

#[tokio::test]
async fn not_modified_does_not_renew_a_snapshot_that_expired_in_flight() {
    let db = std::sync::Arc::new(mem_db());
    let server = serve({
        let db = db.clone();
        move |req| {
            if req.to_lowercase().contains("if-none-match") {
                let guard = db.lock().unwrap();
                guard
                    .conn()
                    .execute(
                        "UPDATE launchpad_feed_cache SET cached_at=?1",
                        [crate::now_secs() - 14 * 86400],
                    )
                    .unwrap();
                guard
                    .conn()
                    .execute("UPDATE api_etag_cache SET last_checked_at=42", [])
                    .unwrap();
                Reply::status("304 Not Modified")
            } else {
                Reply::ok(MANIFEST).header("ETag", r#""v1""#)
            }
        }
    })
    .await;
    let url = format!("{}{}", server.base, URL_PATH);
    let http = client();
    load_launchpad_manifest(&db, &http, &url, None, false)
        .await
        .unwrap();
    assert!(load_launchpad_manifest(&db, &http, &url, None, false)
        .await
        .is_err());
    let guard = db.lock().unwrap();
    assert!(guard.get_launchpad_feed_cache(&url).unwrap().is_none());
    let tags = guard
        .get_etag_entries_batch(std::slice::from_ref(&url))
        .unwrap();
    assert_eq!(tags[&url].last_checked_at, 42);
}

#[tokio::test]
async fn force_refresh_skips_conditional_header() {
    let server = serve(|_| Reply::ok(MANIFEST).header("ETag", "W/\"v1\"")).await;
    let url = format!("{}{}", server.base, URL_PATH);
    let db = mem_db();
    load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .unwrap();
    load_launchpad_manifest(&db, &client(), &url, None, true)
        .await
        .unwrap();
    assert!(!server.requests()[1]
        .to_ascii_lowercase()
        .contains("if-none-match"));
}

#[tokio::test]
async fn upstream_failure_falls_back_to_stale_snapshot() {
    let url = format!("http://{}{}", dead_addr(), URL_PATH);
    let db = mem_db();
    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(&url, MANIFEST)
        .unwrap();
    let load = load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .unwrap();
    assert!(load.is_stale);
    assert_eq!(load.manifest.items.len(), 2);
}

#[tokio::test]
async fn expired_snapshot_cannot_back_preflight_or_failed_refresh() {
    let server = serve(|_| Reply::status("500 Internal Server Error")).await;
    for url in [
        format!("{}{}", server.base, URL_PATH),
        format!("http://{}{}", dead_addr(), URL_PATH),
    ] {
        let db = mem_db();
        {
            let guard = db.lock().unwrap();
            guard.save_launchpad_feed_cache(&url, MANIFEST).unwrap();
            guard
                .conn()
                .execute(
                    "UPDATE launchpad_feed_cache SET cached_at = ?1",
                    [crate::now_secs() - 14 * 86400],
                )
                .unwrap();
            assert_eq!(count(&guard, "launchpad_feed_cache"), 1);
        }
        let result = load_launchpad_manifest(&db, &client(), &url, None, false).await;
        assert!(result.is_err(), "expired rows cannot serve as offline data");
        assert!(snapshot_item(&db.lock().unwrap(), &url, "acme/hyper-term").is_none());
    }
}

#[tokio::test]
async fn malformed_json_and_5xx_without_snapshot_error_out() {
    let server = serve(|_| Reply::ok("<html>portal</html>")).await;
    let url = format!("{}{}", server.base, URL_PATH);
    let db = mem_db();
    assert!(load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .is_err());

    let server = serve(|_| Reply::status("500 Internal Server Error")).await;
    let url = format!("{}{}", server.base, URL_PATH);
    assert!(load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .is_err());
}

#[tokio::test]
async fn malformed_json_keeps_previous_snapshot() {
    let server = serve(|_| Reply::ok("{\"version\": 9}")).await;
    let url = format!("{}{}", server.base, URL_PATH);
    let db = mem_db();
    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(&url, MANIFEST)
        .unwrap();
    let load = load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .unwrap();
    assert!(load.is_stale);
    let (payload, _) = db
        .lock()
        .unwrap()
        .get_launchpad_feed_cache(&url)
        .unwrap()
        .unwrap();
    assert_eq!(payload, MANIFEST);
}

#[tokio::test]
async fn oversized_payload_is_rejected() {
    let huge = format!(
        "{{\"version\":1,\"items\":[],\"pad\":\"{}\"}}",
        "x".repeat(crate::db::launchpad::LAUNCHPAD_FEED_CACHE_MAX_BYTES)
    );
    let server = serve(move |_| Reply::ok(huge.clone())).await;
    let url = format!("{}{}", server.base, URL_PATH);
    let db = mem_db();
    assert!(load_launchpad_manifest(&db, &client(), &url, None, false)
        .await
        .is_err());
    assert!(db
        .lock()
        .unwrap()
        .get_launchpad_feed_cache(&url)
        .unwrap()
        .is_none());
}

#[test]
fn hydration_never_touches_catalog_tables_and_stamps_cataloged_items() {
    let db = Database::open_in_memory().unwrap();
    let catalog = crate::github::CatalogService::new_empty();
    let seeded: crate::github::models::CatalogItem = serde_json::from_value(serde_json::json!({
        "id": "rustdesk/rustdesk", "name": "RustDesk", "owner": "rustdesk", "repo": "rustdesk",
        "icon": "", "icon_bg": "", "description": "", "category": "network",
        "category_name": "网络", "aliases": [], "default_version": "latest", "license": "AGPL-3.0",
        "stars": 1, "forks": 0, "is_verified": true, "platforms": ["windows"]
    }))
    .unwrap();
    catalog.update_items(vec![seeded]);
    let catalog_rows = count(&db, "catalog_apps");
    let custom_rows = count(&db, "custom_apps");

    let manifest =
        crate::launchpad::sanitize_manifest(crate::launchpad::parse_manifest(MANIFEST).unwrap());
    let (_, mut items) = crate::launchpad::partition_spotlight_and_recent(&manifest, 0);
    let mut cycle = crate::db::AppIconCycle::new("acme/hyper-term", "acme", "hyper-term");
    crate::icons::merge_detail_icon(
        &mut cycle,
        2,
        "https://example.test/from-search.png",
        false,
        crate::now_secs(),
    );
    db.upsert_icon_cycle(&cycle).unwrap();
    let core = &mut items
        .iter_mut()
        .find(|item| item.summary.core.id == "acme/hyper-term")
        .unwrap()
        .summary
        .core;
    core.icon.clear();
    core.platforms.clear();
    hydrate_entries(&db, &catalog, &mut items, false, 0);

    assert_eq!(count(&db, "catalog_apps"), catalog_rows);
    assert_eq!(count(&db, "custom_apps"), custom_rows);
    assert!(db.get_repo_card("acme/hyper-term").unwrap().is_some());
    assert!(db.get_repo_card("rustdesk/rustdesk").unwrap().is_none());
    let rd = items
        .iter()
        .find(|e| e.summary.core.id == "rustdesk/rustdesk")
        .unwrap();
    assert_eq!(rd.summary.core.is_cataloged, Some(true));
    let ht = items
        .iter()
        .find(|e| e.summary.core.id == "acme/hyper-term")
        .unwrap();
    assert_ne!(ht.summary.core.is_cataloged, Some(true));
    assert!(ht.summary.core.icon.is_empty() && ht.summary.core.platforms.is_empty());
    let card = db.get_repo_card("acme/hyper-term").unwrap().unwrap();
    assert!(!card.summary.core.icon.starts_with("data:"));
}

#[test]
fn hydration_overlays_local_star_state_only_when_logged_in() {
    let db = Database::open_in_memory().unwrap();
    db.set_starred("acme", "hyper-term", true).unwrap();
    let catalog = crate::github::CatalogService::new_empty();
    let manifest = crate::launchpad::parse_manifest(MANIFEST).unwrap();
    let (_, mut items) = crate::launchpad::partition_spotlight_and_recent(&manifest, 0);
    let mut anon = items.clone();
    hydrate_entries(&db, &catalog, &mut items, true, 0);
    let ht = items
        .iter()
        .find(|e| e.summary.core.id == "acme/hyper-term")
        .unwrap();
    assert!(ht.viewer_has_starred);

    hydrate_entries(&db, &catalog, &mut anon, false, 0);
    assert!(anon.iter().all(|e| !e.viewer_has_starred));
}

#[test]
fn persisted_discussion_state_survives_restart_hydration_and_clears_viewer_flag_on_logout() {
    let manifest_with_disc = r#"{
      "version": 1,
      "generated_at": "2026-11-17T03:23:57Z",
      "pinned": [],
      "items": [
        {"id": "supermc5657/z-viewer", "name": "ZViewer", "owner": "superMC5657", "repo": "z-viewer",
         "forge": "github", "forge_host": "github.com", "icon": "",
         "maker_note": "hi", "launched_at": "2026-11-17T03:03:31Z",
         "stars": 0, "discussion_repo": "superMC5657/yezi-launchpad", "discussion_number": 3,
         "discussion_comments_count": 0, "discussion_upvotes": 0}
      ]
    }"#;
    let db = Database::open_in_memory().unwrap();
    let url = "https://raw.githubusercontent.com/superMC5657/yezi-launchpad/main/launchpad.json";
    db.save_launchpad_feed_cache(url, manifest_with_disc)
        .unwrap();
    let manifest = crate::launchpad::parse_manifest(manifest_with_disc).unwrap();
    let manifest_ts =
        crate::launchpad::parse_rfc3339_secs(manifest.generated_at.as_deref().unwrap()).unwrap();

    // Only a confirmed empty discussion is a safe zero baseline.
    db.upsert_launchpad_discussion_state(&crate::db::LaunchpadDiscussionUpsert {
        discussion_repo: "superMC5657/yezi-launchpad".into(),
        discussion_number: 3,
        node_id: None,
        upvote_count: 0,
        authoritative_upvotes: true,
        comments_count: Some(0),
        viewer_has_upvoted: Some(false),
        stars: None,
        forks: None,
        latest_version: None,
        synced_at: manifest_ts,
    })
    .unwrap();
    // 用户会话内：顶帖 + 评论 2 条 + Star，写入本地 SQLite
    db.record_launchpad_upvote(
        "superMC5657/yezi-launchpad",
        3,
        "D_kwDOVwccks4ArNkl",
        1,
        true,
        manifest_ts + 10,
    )
    .unwrap();
    db.record_launchpad_comment_added("superMC5657/yezi-launchpad", 3, None, manifest_ts + 20)
        .unwrap();
    db.record_launchpad_comment_added("superMC5657/yezi-launchpad", 3, None, manifest_ts + 30)
        .unwrap();
    db.set_starred("superMC5657", "z-viewer", true).unwrap();
    db.adjust_launchpad_repo_stars("superMC5657", "z-viewer", 1)
        .unwrap();

    // 模拟应用重启：静态 launchpad.json 仍为全 0，但从同一 SQLite 重新水合
    let catalog = crate::github::CatalogService::new_empty();
    let (_, mut restarted) =
        crate::launchpad::partition_spotlight_and_recent(&manifest, manifest_ts + 60);
    hydrate_entries(&db, &catalog, &mut restarted, true, manifest_ts);
    let zv = &restarted[0];
    assert_eq!(zv.discussion_upvotes, 1);
    assert_eq!(zv.discussion_comments_count, Some(2));
    assert!(zv.viewer_has_upvoted);
    assert!(zv.viewer_has_starred);
    assert_eq!(zv.summary.core.stars, 1);
    assert_eq!(zv.discussion_node_id.as_deref(), Some("D_kwDOVwccks4ArNkl"));

    // 模拟登出后重新水合：本人态清零，公开计数保留
    crate::oauth::revoke_oauth_session(
        &crate::CatalogContext::default(),
        &db,
        &std::sync::Mutex::new(None),
        crate::oauth::RevokeReason::ManualLogout,
    )
    .unwrap();
    let (_, mut logged_out) =
        crate::launchpad::partition_spotlight_and_recent(&manifest, manifest_ts + 120);
    hydrate_entries(&db, &catalog, &mut logged_out, false, manifest_ts);
    assert_eq!(logged_out[0].discussion_upvotes, 1);
    assert_eq!(logged_out[0].discussion_comments_count, Some(2));
    assert!(!logged_out[0].viewer_has_upvoted);
    assert!(!logged_out[0].viewer_has_starred);
}

#[tokio::test]
async fn pulse_ignores_rebound_discussion_before_persistence_and_projection() {
    use std::sync::Arc;
    let db = Arc::new(mem_db());
    let source = "https://example.test/launchpad.json";
    let original = r#"{"version":1,"items":[
        {"id":"o/a","owner":"o","repo":"a","discussion_repo":"o/board","discussion_number":1},
        {"id":"o/b","owner":"o","repo":"b","discussion_repo":"o/board","discussion_number":2}
    ]}"#;
    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(source, original)
        .unwrap();
    let server = serve({
        let db = db.clone();
        move |_| {
            let rebound = original.replace(r#""discussion_number":1"#, r#""discussion_number":3"#);
            db.lock()
                .unwrap()
                .save_launchpad_feed_cache(source, &rebound)
                .unwrap();
            Reply::ok(
                r#"{"data":{
                "d0":{"discussion":{"id":"D_old","upvoteCount":7,"viewerHasUpvoted":true}},
                "d1":{"discussion":{"id":"D_kept","upvoteCount":8,"viewerHasUpvoted":true}}
            }}"#,
            )
        }
    })
    .await;
    let token = Mutex::new(Some("fixture".to_string()));
    let pulses = sync_discussions(
        &db,
        &crate::github::CatalogService::new_empty(),
        &client(),
        &server.base,
        source,
        super::social::SocialRequest::begin(
            &token,
            &Default::default(),
            Some("fixture".to_string()),
            true,
        ),
        false,
    )
    .await
    .unwrap();
    assert_eq!(
        pulses.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["o/b"]
    );
    assert_eq!(pulses[0].discussion_node_id.as_deref(), Some("D_kept"));
    let guard = db.lock().unwrap();
    assert!(guard
        .get_launchpad_discussion_state("o/board", 1)
        .unwrap()
        .is_none());
    assert!(guard
        .get_launchpad_discussion_state("o/board", 3)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn sync_launchpad_discussions_fetches_live_graphql_and_persists_for_offline_restart() {
    let manifest_raw = r#"{
      "version": 1,
      "generated_at": "2026-11-17T03:23:57Z",
      "pinned": [],
      "items": [
        {"id": "supermc5657/z-viewer", "name": "ZViewer", "owner": "superMC5657", "repo": "z-viewer",
         "forge": "github", "forge_host": "github.com", "icon": "",
         "maker_note": "hi", "launched_at": "2026-11-17T03:03:31Z",
         "stars": 0, "latest_version": "v0.3.2",
         "discussion_repo": "superMC5657/yezi-launchpad", "discussion_number": 3,
         "discussion_comments_count": 0, "discussion_upvotes": 0}
      ]
    }"#;
    let gql_server = serve(|_| {
        Reply::ok(
            r#"{"data":{
              "d0":{"discussion":{
                "id":"D_live_3","upvoteCount":6,"viewerCanUpvote":true,"viewerHasUpvoted":true,
                "reactionGroups":[],
                "comments":{"totalCount":1,"nodes":[{"replies":{"totalCount":2}}]}
              }},
              "r0":{"stargazerCount":15,"forkCount":2,"viewerHasStarred":true,"latestRelease":{"tagName":"v0.4.0"}}
            }}"#,
        )
    })
    .await;

    let source_url = "https://example.com/launchpad.json";
    let db = mem_db();
    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(source_url, manifest_raw)
        .unwrap();
    let catalog = crate::github::CatalogService::new_empty();

    let pulses = sync_discussions(
        &db,
        &catalog,
        &client(),
        &gql_server.base,
        source_url,
        super::social::SocialRequest::begin(
            &std::sync::Mutex::new(Some("gho_test".to_string())),
            &Default::default(),
            Some("gho_test".to_string()),
            true,
        ),
        false,
    )
    .await
    .unwrap();
    assert_eq!(pulses.len(), 1);
    assert_eq!(pulses[0].discussion_upvotes, Some(6));
    assert_eq!(pulses[0].discussion_comments_count, Some(3));
    assert_eq!(pulses[0].viewer_has_upvoted, Some(true));
    assert_eq!(pulses[0].stars, Some(15));
    assert_eq!(pulses[0].latest_version.as_deref(), Some("v0.4.0"));
    assert_eq!(pulses[0].viewer_has_starred, Some(true));

    // repo_card_cache 必须也收到来自 pulse 的最新星数与版本（非嵌套事务写透）
    let card = db
        .lock()
        .unwrap()
        .get_repo_card("supermc5657/z-viewer")
        .unwrap()
        .unwrap();
    assert_eq!(card.summary.core.stars, 15);
    assert_eq!(card.summary.core.latest_version, "v0.4.0");

    // 紧接着模拟断网重启：仅靠本地 SQLite 水合即可还原刚才从 discussions 拿到的全部最新卡片数据
    let manifest = crate::launchpad::parse_manifest(manifest_raw).unwrap();
    let (_, mut items) = crate::launchpad::partition_spotlight_and_recent(&manifest, 0);
    {
        let guard = db.lock().unwrap();
        hydrate_entries(&guard, &catalog, &mut items, true, 0);
    }
    assert_eq!(items[0].discussion_upvotes, 6);
    assert_eq!(items[0].discussion_comments_count, Some(3));
    assert!(items[0].viewer_has_upvoted);
    assert!(items[0].viewer_has_starred);
    assert_eq!(items[0].summary.core.stars, 15);
    assert_eq!(items[0].summary.core.latest_version, "v0.4.0");
    assert_eq!(count(&db.lock().unwrap(), "catalog_apps"), 0);
    assert_eq!(count(&db.lock().unwrap(), "custom_apps"), 0);

    // 匿名 REST 通道再次同步（REST 不返回原生 upvote_count，+1=0）：更新评论数为 5，但不冲零原生顶帖 6
    let rest_server = serve(|_| {
        Reply::ok(r#"{"node_id":"D_live_3","number":3,"title":"ZViewer","body":"x","comments":5,"reactions":{"+1":0}}"#)
            .header("ETag", "W/\"d3\"")
    })
    .await;
    let anon_pulses = sync_discussions(
        &db,
        &catalog,
        &client(),
        &rest_server.base,
        source_url,
        super::social::SocialRequest::begin(
            &std::sync::Mutex::new(None),
            &Default::default(),
            None,
            true,
        ),
        true,
    )
    .await
    .unwrap();
    assert_eq!(anon_pulses.len(), 1);
    assert_eq!(anon_pulses[0].discussion_comments_count, Some(5));
    assert_eq!(anon_pulses[0].discussion_upvotes, Some(6));
    assert_eq!(anon_pulses[0].viewer_has_upvoted, Some(false));
}

#[tokio::test]
async fn partial_graphql_response_and_newer_manifest_do_not_corrupt_counts_or_repo_stats() {
    let manifest_v1 = r#"{
      "version": 1,
      "generated_at": "2026-11-17T03:00:00Z",
      "pinned": [],
      "items": [
        {"id": "supermc5657/z-viewer", "name": "ZViewer", "owner": "superMC5657", "repo": "z-viewer",
         "forge": "github", "forge_host": "github.com", "icon": "",
         "maker_note": "hi", "launched_at": "2026-11-17T02:00:00Z",
         "stars": 10, "forks": 1, "latest_version": "v0.3.2",
         "discussion_repo": "superMC5657/yezi-launchpad", "discussion_number": 3,
         "discussion_comments_count": 7, "discussion_upvotes": 4}
      ]
    }"#;
    // v2 的 generated_at 必须晚于 `sync_discussions` 按真实时钟写入的 `repo_synced_at`，因此相对当前时间生成。
    let v2_generated_at = format!(
        "{}T00:00:00Z",
        crate::date_utils::format_epoch_secs_ymd(crate::date_utils::now_secs() + 30 * 86_400)
    );
    let manifest_v2 = r#"{
      "version": 1,
      "generated_at": "__V2_GENERATED_AT__",
      "pinned": [],
      "items": [
        {"id": "supermc5657/z-viewer", "name": "ZViewer", "owner": "superMC5657", "repo": "z-viewer",
         "forge": "github", "forge_host": "github.com", "icon": "",
         "maker_note": "hi", "launched_at": "2026-11-17T02:00:00Z",
         "stars": 88, "forks": 9, "latest_version": "v0.9.0",
         "discussion_repo": "superMC5657/yezi-launchpad", "discussion_number": 3,
         "discussion_comments_count": 7, "discussion_upvotes": 4}
      ]
    }"#
    .replace("__V2_GENERATED_AT__", &v2_generated_at);
    let source_url = "https://example.com/launchpad.json";
    let db = mem_db();
    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(source_url, manifest_v1)
        .unwrap();
    let catalog = crate::github::CatalogService::new_empty();

    // 1. 局部 GraphQL 只返回 r0（repo 统计），d0 为 null：不得把 comments_count 冲成 0，应保留静态清单基线 7 与 4
    let partial_gql = serve(|_| {
        Reply::ok(
            r#"{"data":{
              "d0":{"discussion":null},
              "r0":{"stargazerCount":12,"forkCount":2,"viewerHasStarred":false,"latestRelease":{"tagName":"v0.3.3"}}
            }}"#,
        )
    })
    .await;
    let pulses = sync_discussions(
        &db,
        &catalog,
        &client(),
        &partial_gql.base,
        source_url,
        super::social::SocialRequest::begin(
            &std::sync::Mutex::new(Some("gho_test".to_string())),
            &Default::default(),
            Some("gho_test".to_string()),
            true,
        ),
        false,
    )
    .await
    .unwrap();
    assert_eq!(pulses[0].discussion_comments_count, Some(7));
    assert_eq!(pulses[0].discussion_upvotes, Some(4));
    assert_eq!(pulses[0].stars, Some(12));

    // 2. 随后本地一次顶帖交互（只改 discussion，不拉取 repo），不得把 repo_synced_at 虚增到未来，
    //    因此新版 launchpad.json (v2, generated_at > repo_synced_at) 的 stars=88 / v0.9.0 必须生效。
    let v2 = crate::launchpad::parse_manifest(&manifest_v2).unwrap();
    let v2_ts = crate::launchpad::parse_rfc3339_secs(v2.generated_at.as_deref().unwrap()).unwrap();
    db.lock()
        .unwrap()
        .record_launchpad_upvote("superMC5657/yezi-launchpad", 3, "D_3", 5, true, v2_ts + 60)
        .unwrap();

    let (_, mut items) = crate::launchpad::partition_spotlight_and_recent(&v2, v2_ts + 120);
    {
        let guard = db.lock().unwrap();
        hydrate_entries(&guard, &catalog, &mut items, true, v2_ts);
    }
    assert_eq!(items[0].discussion_upvotes, 5);
    assert_eq!(items[0].discussion_comments_count, Some(7));
    assert_eq!(items[0].summary.core.stars, 88);
    assert_eq!(items[0].summary.core.forks, 9);
    assert_eq!(items[0].summary.core.latest_version, "v0.9.0");
}

#[tokio::test]
async fn verify_custom_icon_d8_validates_png_and_rejects_html() {
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    png.resize(320, 0);
    let png_server = serve(move |req| {
        if req.starts_with("HEAD ") {
            Reply::status("405 Method Not Allowed")
        } else {
            Reply::status("206 Partial Content")
                .header("Content-Type", "image/png")
                .body(png.clone())
        }
    })
    .await;
    assert!(verify_custom_icon_d8(&client(), &format!("{}/logo.png", png_server.base)).await);
    assert_eq!(png_server.hits(), 2);
    assert!(png_server.requests()[0].starts_with("HEAD "));
    assert!(png_server.requests()[1]
        .to_ascii_lowercase()
        .contains("range: bytes=0-65535"));

    let tiny_server = serve(|req| {
        if req.starts_with("HEAD ") {
            Reply::status("405 Method Not Allowed")
        } else {
            Reply::status("206 Partial Content")
                .header("Content-Type", "image/png")
                .body(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec())
        }
    })
    .await;
    assert!(!verify_custom_icon_d8(&client(), &format!("{}/tiny.png", tiny_server.base)).await);

    let miss_server = serve(|_| Reply::status("404 Not Found")).await;
    assert!(!verify_custom_icon_d8(&client(), &format!("{}/missing.png", miss_server.base)).await);
    assert_eq!(miss_server.hits(), 1);

    let html_server =
        serve(|_| Reply::ok("<html>not an image</html>").header("Content-Type", "text/html")).await;
    assert!(!verify_custom_icon_d8(&client(), &format!("{}/logo.png", html_server.base)).await);
    assert_eq!(html_server.hits(), 1);
}

#[test]
fn is_id_in_launchpad_snapshot_detects_existing_entries() {
    let db = Database::open_in_memory().unwrap();
    let url = "https://example.com/launchpad.json";
    db.save_launchpad_feed_cache(url, MANIFEST).unwrap();
    assert!(snapshot_item(&db, url, "acme/hyper-term").is_some());
    assert!(snapshot_item(&db, url, "RustDesk/RustDesk").is_some());
    assert!(snapshot_item(&db, url, "other/missing").is_none());
}

#[tokio::test]
async fn resolve_preflight_icon_rejects_http_and_data_schemes() {
    let coord = crate::forge::RepositoryUrlParser::parse("acme/demo").unwrap();
    let c = client();

    let http_res =
        resolve_preflight_icon(&c, &c, &coord, None, Some("http://example.com/a.png")).await;
    assert!(matches!(
        http_res,
        crate::launchpad::PreflightIconOutcome::CustomInvalidScheme(_)
    ));

    let data_res =
        resolve_preflight_icon(&c, &c, &coord, None, Some("data:image/png;base64,iVBOR")).await;
    assert!(matches!(
        data_res,
        crate::launchpad::PreflightIconOutcome::CustomInvalidScheme(_)
    ));
}

#[tokio::test]
async fn retryable_primary_failure_adopts_validated_mirror_without_saving_etag() {
    let mirror = serve(|_| Reply::ok(MANIFEST).header("ETag", "W/\"mirror\"")).await;
    let url = format!("http://{}{}", dead_addr(), URL_PATH);
    let db = mem_db();
    db.lock()
        .unwrap()
        .save_etag(&url, "W/\"old\"", "", 1)
        .unwrap();
    let load = load_launchpad_manifest(&db, &client(), &url, Some(&mirror.base), false)
        .await
        .unwrap();
    assert!(!load.is_stale);
    assert_eq!(load.manifest.items.len(), 2);
    assert!(!mirror.requests()[0]
        .to_ascii_lowercase()
        .contains("if-none-match"));
    let guard = db.lock().unwrap();
    assert!(guard.get_launchpad_feed_cache(&url).unwrap().is_some());
    assert_eq!(
        guard.get_etag(&url).unwrap(),
        None,
        "mirror ETag never persisted"
    );
}

#[tokio::test]
async fn invalid_mirror_manifest_is_rejected_and_falls_back_to_snapshot() {
    let bad =
        r#"{"version":1,"items":[{"id":"../escape","name":"x","owner":"..","repo":"escape"}]}"#;
    let mirror = serve(move |_| Reply::ok(bad)).await;
    let url = format!("http://{}{}", dead_addr(), URL_PATH);
    let db = mem_db();
    let err = load_launchpad_manifest(&db, &client(), &url, Some(&mirror.base), false)
        .await
        .unwrap_err();
    assert!(err.contains("镜像清单校验失败"), "{err}");

    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(&url, MANIFEST)
        .unwrap();
    let load = load_launchpad_manifest(&db, &client(), &url, Some(&mirror.base), false)
        .await
        .unwrap();
    assert!(load.is_stale);
}

#[tokio::test]
async fn non_retryable_primary_failure_never_hits_mirror() {
    let primary = serve(|_| Reply::status("404 Not Found")).await;
    let mirror = serve(|_| Reply::ok(MANIFEST)).await;
    let url = format!("{}{}", primary.base, URL_PATH);
    let err = load_launchpad_manifest(&mem_db(), &client(), &url, Some(&mirror.base), false)
        .await
        .unwrap_err();
    assert!(err.contains("404"), "{err}");
    assert_eq!(mirror.hits(), 0);
}

fn rest_discussion_key(number: u64) -> String {
    format!(
        "{}/repos/o/r/discussions/{number}",
        crate::github::GITHUB_API_BASE
    )
}

fn rest_comments_key(number: u64) -> String {
    format!(
        "{}/comments?per_page={}",
        rest_discussion_key(number),
        crate::github::discussions::COMMENTS_PAGE_SIZE
    )
}

fn seed_anonymous_cache(db: &Mutex<Database>, number: u64) {
    let g = db.lock().unwrap();
    g.save_etag(&rest_discussion_key(number), "W/\"d\"", "{}", 1)
        .unwrap();
    g.save_etag(&rest_comments_key(number), "W/\"c\"", "[]", 1)
        .unwrap();
}

#[tokio::test]
async fn legacy_manifest_node_cannot_redirect_a_topic_write() {
    use serde_json::json;
    let server = crate::test_support::serve_concurrent(|request| async move {
        let body: serde_json::Value = serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        let vars = &body["variables"];
        if request.contains("addUpvote") {
            let subject = json!({"id": vars["subjectId"], "upvoteCount": 2, "viewerHasUpvoted": true});
            return Reply::ok(json!({"data": {"addUpvote": {"subject": subject}}}).to_string());
        }
        if vars != &json!({"owner":"acme","repo":"new","number":22}) {
            return Reply::status("400 Bad Request");
        }
        Reply::ok(r#"{"data":{"repository":{"discussion":{"id":"D_22","viewerCanUpvote":true,"locked":false}}}}"#)
    }).await;
    let source = "https://demo.invalid/feed.json";
    let legacy = r#"{"version":1,"items":[{"id":"acme/demo","discussion_repo":"acme/new",
        "discussion_number":22,"discussion_url":"https://github.com/acme/new/discussions/22","discussion_node_id":"D_1"}]}"#;
    let db = mem_db();
    let entry = {
        let guard = db.lock().unwrap();
        guard.save_launchpad_feed_cache(source, legacy).unwrap();
        // 旧客户端可能还把错误节点写进了正确坐标的脉冲行。
        guard
            .record_launchpad_upvote("acme/new", 22, "D_1", 9, false, 1)
            .unwrap();
        snapshot_item(&guard, source, "acme/demo").unwrap()
    };
    let clock = Default::default();
    let tokens = Mutex::new(Some("tok".to_string()));
    let open = || super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(&tokens, &clock, Some("tok".into()), false),
    };
    let old = entry.discussion_node_id.as_deref();
    assert!(open()
        .toggle_upvote("acme/new", 22, old, false)
        .await
        .is_err());
    assert!(open()
        .add_comment("acme/new", 22, old, "body", None)
        .await
        .is_err());
    assert!(open()
        .toggle_reaction("acme/new", 22, "D_1", "THUMBS_UP", false)
        .await
        .is_err());
    assert_eq!(
        server.hits(),
        1,
        "unverified or conflicting hints cannot be used for a mutation"
    );
    assert!(!server.requests()[0].contains("mutation"));
    let voted = open()
        .toggle_upvote("acme/new", 22, Some("D_22"), false)
        .await
        .unwrap();
    assert_eq!(voted.subject_id, "D_22");
    assert_eq!(
        server.hits(),
        2,
        "verified node should not require another lookup"
    );
    let row = db
        .lock()
        .unwrap()
        .get_launchpad_discussion_state("acme/new", 22)
        .unwrap()
        .unwrap();
    assert_eq!((row.node_id.as_str(), row.upvote_count), ("D_22", 2));
}

#[tokio::test]
async fn exported_bindings_resolve_into_their_own_votes_and_cache_rows() {
    use serde_json::json;
    let server = crate::test_support::serve_concurrent(|req| async move {
        let body: serde_json::Value =
            serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap();
        let vars = &body["variables"];
        let data = if req.contains("addUpvote") {
            json!({"addUpvote":{"subject":{"id":vars["subjectId"],"upvoteCount":1,"viewerHasUpvoted":true}}})
        } else {
            let owner = vars["owner"].as_str().unwrap_or("");
            if !owner.eq_ignore_ascii_case("superMC5657") || vars["repo"] != "yezi-launchpad" {
                return Reply::status("400 Bad Request");
            }
            let node = match vars["number"].as_u64() {
                Some(1) => "D_old_1",
                Some(2) => "D_2",
                Some(3) => "D_3",
                Some(11) => "D_11",
                _ => return Reply::status("400 Bad Request"),
            };
            json!({"repository":{"discussion":{"id":node,"locked":false,"viewerCanUpvote":true}}})
        };
        Reply::ok(json!({"data":data}).to_string())
    }).await;
    let db = mem_db();
    let source = "https://demo.invalid/feed.json";
    let feed = include_str!("../../../../tests/fixtures/launchpad-projects-feed.json");
    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(source, feed)
        .unwrap();
    let clock = Default::default();
    let tokens = Mutex::new(Some("tok".into()));
    for (project, expected) in [
        ("team/tool", "D_old_1"),
        ("gitlab:team/tool", "D_2"),
        ("gitlab:team/sub/tool", "D_3"),
        ("gitlab:team/sub/group/tool", "D_11"),
    ] {
        let item = snapshot_item(&db.lock().unwrap(), source, project).unwrap();
        let repo = &item.discussion_repo;
        let number = item.discussion_number;
        let service = super::discussion::LaunchpadDiscussions {
            db: &db,
            client: client(),
            api_base: &server.base,
            request: super::social::SocialRequest::begin(
                &tokens,
                &clock,
                Some("tok".into()),
                false,
            ),
        };
        let vote = service
            .toggle_upvote(repo, number, item.discussion_node_id.as_deref(), false)
            .await
            .unwrap();
        assert_eq!(vote.subject_id, expected);
        let state = db
            .lock()
            .unwrap()
            .get_launchpad_discussion_state(repo, number)
            .unwrap()
            .unwrap();
        assert_eq!(state.node_id, expected);
    }
    assert_eq!(server.hits(), 8, "one lookup and one mutation per binding");
}

#[tokio::test]
async fn pulse_proof_avoids_a_second_lookup_but_does_not_survive_session_reset() {
    let server = crate::test_support::serve_concurrent(|req| async move {
        if req.contains("d0: repository") {
            return Reply::ok(r#"{"data":{"d0":{"discussion":{"id":"D_7","upvoteCount":2,"viewerCanUpvote":true,"viewerHasUpvoted":false,"comments":{"totalCount":0,"nodes":[]}}}}}"#);
        }
        if req.contains("addUpvote") {
            return Reply::ok(r#"{"data":{"addUpvote":{"subject":{"id":"D_7","upvoteCount":3,"viewerHasUpvoted":true}}}}"#);
        }
        Reply::status("500 Internal Server Error")
    }).await;
    let source = "https://demo.invalid/board.json";
    let db = mem_db();
    let feed =
        r#"{"version":1,"items":[{"id":"o/app","discussion_repo":"o/r","discussion_number":7}]}"#;
    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(source, feed)
        .unwrap();
    let clock = Default::default();
    let tokens = Mutex::new(Some("tok".to_string()));
    let request =
        |pulse| super::social::SocialRequest::begin(&tokens, &clock, Some("tok".into()), pulse);
    let open = || super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: request(false),
    };
    let catalog = crate::github::CatalogService::new_empty();
    let pulse = sync_discussions(
        &db,
        &catalog,
        &client(),
        &server.base,
        source,
        request(true),
        true,
    )
    .await
    .unwrap();
    let hint = pulse[0].discussion_node_id.as_deref();
    assert_eq!(hint, Some("D_7"));
    assert!(open().toggle_upvote("O/R", 7, hint, false).await.is_ok());
    assert_eq!(server.hits(), 2, "one live pulse, one mutation");
    clock.lock().unwrap().reset();
    assert!(open().toggle_upvote("o/r", 7, hint, false).await.is_err());
    assert_eq!(server.hits(), 3);
    assert!(!server.requests()[2].contains("mutation"));
}

#[tokio::test]
async fn reaction_fallback_checks_the_session_after_native_vote_returns() {
    use super::social::{SocialClock, SocialRequest};
    use std::sync::Arc;

    #[derive(Clone, Copy)]
    enum Change {
        Session,
        Token,
        Node,
        None,
    }
    for (removing, change) in [
        (false, Change::Session),
        (false, Change::Token),
        (true, Change::Session),
        (true, Change::Token),
        (false, Change::Node),
        (true, Change::Node),
        (false, Change::None),
        (true, Change::None),
    ] {
        let clock = Arc::new(Mutex::new(SocialClock::default()));
        let tokens = Arc::new(Mutex::new(Some("tok".to_owned())));
        let session = clock.clone();
        let auth = tokens.clone();
        let server = serve(move |req| {
            if req.contains("discussion(number:") {
                return Reply::ok(r#"{"data":{"repository":{"discussion":{"id":"D_7","locked":false,"viewerCanUpvote":true}}}}"#);
            }
            if req.contains(if removing { "removeUpvote" } else { "addUpvote" }) {
                match change {
                    Change::Session => session.lock().unwrap().reset(),
                    Change::Token => *auth.lock().unwrap() = Some("other".into()),
                    Change::Node => SocialRequest::begin(&auth, &session, Some("tok".into()), false)
                        .remember_node(super::social::thread_key("o/r", 7), super::social::VerifiedTopic {
                            id: "D_other".into(), locked: false, can_upvote: true,
                        }),
                    Change::None => {}
                }
                return Reply::ok(if removing {
                    r#"{"errors":[{"type":"UNPROCESSABLE","message":"disabled"}]}"#
                } else {
                    r#"{"errors":[{"type":"FORBIDDEN","message":"disabled"}]}"#
                });
            }
            if req.contains("removeReaction") {
                return Reply::ok(r#"{"data":{"removeReaction":{"subject":{"id":"D_7","reactionGroups":[{"content":"THUMBS_UP","viewerHasReacted":false,"reactors":{"totalCount":3}}]}}}}"#);
            }
            if req.contains("addReaction") {
                return Reply::ok(r#"{"data":{"addReaction":{"subject":{"id":"D_7","reactionGroups":[{"content":"THUMBS_UP","viewerHasReacted":true,"reactors":{"totalCount":4}}]}}}}"#);
            }
            Reply::status("400 Bad Request")
        }).await;
        let db = mem_db();
        let service = super::discussion::LaunchpadDiscussions {
            db: &db,
            client: client(),
            api_base: &server.base,
            request: SocialRequest::begin(&tokens, &clock, Some("tok".into()), false),
        };
        let vote = service.toggle_upvote("o/r", 7, Some("D_7"), removing).await;
        let requests = server.requests();
        assert!(requests[1].contains(if removing {
            "removeUpvote"
        } else {
            "addUpvote"
        }));
        if !matches!(change, Change::None) {
            let error = vote.unwrap_err();
            if matches!(change, Change::Node) {
                assert!(error.contains("讨论已变化"));
            } else {
                assert_eq!(error, "GitHub session changed");
            }
            assert_eq!(server.hits(), 2, "lookup and native mutation only");
            assert!(db
                .lock()
                .unwrap()
                .get_launchpad_discussion_state("o/r", 7)
                .unwrap()
                .is_none());
        } else {
            let receipt = vote.unwrap();
            assert_eq!(receipt.mode, super::LaunchpadVoteMode::Reaction);
            assert_eq!(receipt.viewer_has_upvoted, !removing);
            assert_eq!(server.hits(), 3);
            assert!(requests[2].contains(if removing {
                "removeReaction"
            } else {
                "addReaction"
            }));
        }
    }
}

#[tokio::test]
async fn late_reaction_cannot_publish_over_a_replaced_topic() {
    use crate::test_support::serve_concurrent;
    use std::sync::Arc;
    use tokio::sync::Notify;
    for removing in [false, true] {
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let server = serve_concurrent({
            let (started, release) = (started.clone(),release.clone());
            move |req| {
                let (started, release) = (started.clone(),release.clone());
                async move {
                    let action = if removing { "removeReaction" } else { "addReaction" };
                    if req.contains(action) {
                        started.notify_one();
                        release.notified().await;
                        return Reply::ok(serde_json::json!({"data":{(action):{"subject":{
                            "id":"D_old","reactionGroups":[{"content":"THUMBS_UP",
                            "viewerHasReacted":!removing,"reactors":{"totalCount":4}}]
                        }}}}).to_string());
                    }
                    if req.contains("mutation") {
                        return Reply::ok(r#"{"errors":[{"type":"FORBIDDEN","message":"disabled"}]}"#);
                    }
                    Reply::ok(r#"{"data":{"repository":{"discussion":{"id":"D_new","number":7,"viewerCanUpvote":true,"upvoteCount":42,"viewerHasUpvoted":true,"comments":{"totalCount":0,"nodes":[]}}}}}"#)
                }
            }
        }).await;
        let db = mem_db();
        let clock = Default::default();
        let tokens = Mutex::new(Some("tok".into()));
        let open = || super::discussion::LaunchpadDiscussions {
            db: &db,
            client: client(),
            api_base: &server.base,
            request: super::social::SocialRequest::begin(
                &tokens,
                &clock,
                Some("tok".into()),
                false,
            ),
        };
        let first = open();
        first.request.remember_node(
            "o/r#7".into(),
            super::social::VerifiedTopic {
                id: "D_old".into(),
                locked: false,
                can_upvote: true,
            },
        );
        let refresh = async {
            started.notified().await;
            assert_eq!(open().get("o/r", 7, None, true).await.unwrap().id, "D_new");
            release.notify_one();
        };
        let (vote, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(
                first.toggle_upvote("o/r", 7, Some("D_old"), removing),
                refresh
            )
        })
        .await
        .unwrap();
        assert!(vote.unwrap_err().contains("讨论已变化"));
        assert_eq!(server.hits(), 3);
        let row = db
            .lock()
            .unwrap()
            .get_launchpad_discussion_state("o/r", 7)
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                row.node_id.as_str(),
                row.upvote_count,
                row.viewer_has_upvoted
            ),
            ("D_new", 42, Some(true))
        );
    }
}

#[tokio::test]
async fn verified_topic_preserves_lock_and_reaction_fallback() {
    let server = serve(|req| {
        if req.contains("discussion(number:") {
            return Reply::ok(r#"{"data":{"repository":{"discussion":{"id":"D_7","locked":true,"viewerCanUpvote":false}}}}"#);
        }
        if req.contains("addReaction") {
            return Reply::ok(r#"{"data":{"addReaction":{"subject":{"id":"D_7","reactionGroups":[{"content":"THUMBS_UP","viewerHasReacted":true,"reactors":{"totalCount":4}}]}}}}"#);
        }
        Reply::status("400 Bad Request")
    }).await;
    let db = mem_db();
    let clock = Default::default();
    let tokens = Mutex::new(Some("tok".into()));
    let open = || super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(&tokens, &clock, Some("tok".into()), false),
    };
    for hint in [None, Some("D_7")] {
        let error = open()
            .add_comment("o/r", 7, hint, "hi", None)
            .await
            .unwrap_err();
        assert!(error.contains("锁定"), "{error}");
    }
    let vote = open()
        .toggle_upvote("o/r", 7, Some("D_7"), false)
        .await
        .unwrap();
    assert_eq!(vote.mode, super::LaunchpadVoteMode::Reaction);
    assert_eq!(server.hits(), 2, "one lookup and one reaction");
}

#[tokio::test]
async fn upvote_writes_through_and_invalidates_only_discussion_cache() {
    let server = serve(|req| {
        if req.contains("discussion(number:") {
            return Reply::ok(r#"{"data":{"repository":{"discussion":{"id":"D_1","locked":false,"viewerCanUpvote":true}}}}"#);
        }
        Reply::ok(r#"{"data":{"addUpvote":{"subject":{"id":"D_1","upvoteCount":13,"viewerHasUpvoted":true}}}}"#)
    })
    .await;
    let db = mem_db();
    seed_anonymous_cache(&db, 7);
    let clock = Default::default();
    let tokens = std::sync::Mutex::new(Some("tok".to_string()));
    let lp = super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(
            &tokens,
            &clock,
            Some("tok".to_string()),
            false,
        ),
    };
    let r = lp
        .toggle_upvote("o/r", 7, Some("D_1"), false)
        .await
        .unwrap();
    assert_eq!((r.upvote_count, r.viewer_has_upvoted), (13, true));
    let g = db.lock().unwrap();
    let st = g.get_launchpad_discussion_state("o/r", 7).unwrap().unwrap();
    assert_eq!((st.upvote_count, st.viewer_has_upvoted), (13, Some(true)));
    assert_eq!(st.node_id, "D_1");
    assert_eq!(g.get_etag(&rest_discussion_key(7)).unwrap(), None);
    assert!(g.get_etag(&rest_comments_key(7)).unwrap().is_some());
}

#[tokio::test]
async fn comment_writes_through_and_invalidates_discussion_and_comment_caches() {
    let server = serve(|req| {
        if req.contains("discussion(number:") {
            return Reply::ok(r#"{"data":{"repository":{"discussion":{"id":"D_1","locked":false,"viewerCanUpvote":true}}}}"#);
        }
        Reply::ok(r#"{"data":{"addDiscussionComment":{"comment":{"id":"DC_9","body":"hi","discussion":{"comments":{"totalCount":1,"nodes":[{"replies":{"totalCount":11}}]}}}}}}"#)
    })
    .await;
    let db = mem_db();
    seed_anonymous_cache(&db, 7);
    let clock = Default::default();
    let tokens = std::sync::Mutex::new(Some("tok".to_string()));
    let lp = super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(
            &tokens,
            &clock,
            Some("tok".to_string()),
            false,
        ),
    };
    let c = lp
        .add_comment("o/r", 7, Some("D_1"), "hi", None)
        .await
        .unwrap();
    assert_eq!(c.id, "DC_9");
    let g = db.lock().unwrap();
    let st = g.get_launchpad_discussion_state("o/r", 7).unwrap().unwrap();
    assert_eq!(st.comments_count, Some(12));
    assert_eq!(c.comments_total, Some(12));
    assert_eq!(g.get_etag(&rest_discussion_key(7)).unwrap(), None);
    assert_eq!(g.get_etag(&rest_comments_key(7)).unwrap(), None);
}

#[tokio::test]
async fn late_vote_from_previous_viewer_cannot_repopulate_the_cache() {
    let server = serve(|_| Reply::ok(r#"{"data":{"addUpvote":{"subject":{"id":"D_1","upvoteCount":37,"viewerHasUpvoted":true}}}}"#)).await;
    let db = mem_db();
    let clock = Default::default();
    let tokens = std::sync::Mutex::new(Some("first".to_owned()));
    let lp = super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(
            &tokens,
            &clock,
            Some("first".to_owned()),
            false,
        ),
    };
    *tokens.lock().unwrap() = Some("second".to_owned());
    assert!(lp
        .toggle_upvote("o/r", 7, Some("D_1"), false)
        .await
        .unwrap_err()
        .contains("session"));
    assert!(db
        .lock()
        .unwrap()
        .get_launchpad_discussion_state("o/r", 7)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn fallback_topic_reaction_persists_its_actual_vote_not_a_star() {
    let server = serve(|req| {
        if req.contains("discussion(number:") {
            return Reply::ok(r#"{"data":{"repository":{"discussion":{"id":"D_1","locked":false,"viewerCanUpvote":false}}}}"#);
        }
        Reply::ok(r#"{"data":{"addReaction":{"subject":{"id":"D_1","viewerCanUpvote":false,"reactionGroups":[{"content":"THUMBS_UP","viewerHasReacted":true,"reactors":{"totalCount":19}}]}}}}"#)
    }).await;
    let db = mem_db();
    let clock = Default::default();
    let tokens = std::sync::Mutex::new(Some("first".to_owned()));
    let lp = super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(
            &tokens,
            &clock,
            Some("first".to_owned()),
            false,
        ),
    };
    let receipt = lp
        .toggle_reaction("o/r", 7, "D_1", "THUMBS_UP", false)
        .await
        .unwrap();
    let vote = receipt.topic_vote.unwrap();
    assert_eq!((vote.upvote_count, vote.viewer_has_upvoted), (19, true));
    let row = db
        .lock()
        .unwrap()
        .get_launchpad_discussion_state("o/r", 7)
        .unwrap()
        .unwrap();
    assert_eq!(
        (row.upvote_count, row.viewer_has_upvoted, row.stars),
        (19, Some(true), None)
    );
}

#[tokio::test]
async fn writes_require_login_before_touching_network_or_cache() {
    let server = serve(|_| Reply::status("500 Internal Server Error")).await;
    let db = mem_db();
    seed_anonymous_cache(&db, 7);
    let clock = Default::default();
    let tokens = std::sync::Mutex::new(Some("tok".to_string()));
    let lp = super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(&tokens, &clock, None, false),
    };
    let err = lp
        .toggle_upvote("not a repo", 7, None, false)
        .await
        .unwrap_err();
    assert!(err.contains("登录"), "{err}");
    assert_eq!(server.hits(), 0);
    assert!(db
        .lock()
        .unwrap()
        .get_etag(&rest_discussion_key(7))
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn partial_or_misdirected_votes_never_replace_a_confirmed_vote() {
    let server = serve(|req| {
        if req.contains("removeUpvote") {
            Reply::ok(r#"{"data":{"removeUpvote":{"subject":{"id":"D_1"}}}}"#)
        } else {
            Reply::ok(r#"{"data":{"addUpvote":{"subject":{"id":"D_2","upvoteCount":3,"viewerHasUpvoted":true}}}}"#)
        }
    }).await;
    let db = mem_db();
    db.lock()
        .unwrap()
        .record_launchpad_upvote("o/r", 7, "D_1", 17, true, 1)
        .unwrap();
    let clock = Default::default();
    let tokens = Mutex::new(Some("tok".to_string()));
    let lp = super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(&tokens, &clock, Some("tok".into()), false),
    };
    lp.request.remember_node(
        "o/r#7".into(),
        super::social::VerifiedTopic {
            id: "D_1".into(),
            locked: false,
            can_upvote: true,
        },
    );
    for mine in [true, false] {
        assert!(lp.toggle_upvote("o/r", 7, Some("D_1"), mine).await.is_err());
        let state = db
            .lock()
            .unwrap()
            .get_launchpad_discussion_state("o/r", 7)
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                state.node_id.as_str(),
                state.upvote_count,
                state.viewer_has_upvoted
            ),
            ("D_1", 17, Some(true))
        );
    }
    assert_eq!(
        server.hits(),
        2,
        "partial native receipts must not trigger a fallback mutation"
    );
}

#[tokio::test]
async fn later_page_replies_survive_open_post_and_incomplete_revalidation() {
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};
    let posted = AtomicBool::new(false);
    let server = serve(move |req| {
        let mut counts = vec![json!({"replies":{"totalCount":0}});30];
        counts.push(json!({"replies":{"totalCount":2}}));
        let tally = json!({"totalCount":31,"nodes":counts});
        let data = if req.contains("addDiscussionComment") {
            posted.store(true, Ordering::Relaxed);
            // A confirmed new comment with a truncated tally is a delta, not 32.
            json!({"addDiscussionComment":{"comment":{"id":"DC_new","body":"hi","discussion":{
                "comments":{"totalCount":32,"nodes":counts}}}}})
        } else {
            assert!(req.contains("tally: comments(first: 100)"));
            let partial = posted.load(Ordering::Relaxed);
            json!({"repository":{"discussion":{
                "id":"D_1","number":7,"viewerCanUpvote":true,"upvoteCount":17,"viewerHasUpvoted":false,
                "comments":{"totalCount":31,"nodes":&counts[..30],"pageInfo":{"hasNextPage":true,"endCursor":"more"}},
                "tally":if partial {json!({"totalCount":32,"nodes":counts})} else {tally}
            }}})
        };
        Reply::ok(json!({"data":data}).to_string())
    }).await;
    let db = mem_db();
    let clock = Default::default();
    let tokens = Mutex::new(Some("tok".to_string()));
    let open = || super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: super::social::SocialRequest::begin(&tokens, &clock, Some("tok".into()), false),
    };
    let cached = || {
        db.lock()
            .unwrap()
            .get_launchpad_discussion_state("o/r", 7)
            .unwrap()
            .unwrap()
            .comments_count
    };
    let first = open().get("o/r", 7, None, false).await.unwrap();
    assert_eq!(first.comments.len(), 30);
    assert_eq!((first.comments_total, cached()), (Some(33), Some(33)));
    let created = open()
        .add_comment("o/r", 7, Some("D_1"), "hi", None)
        .await
        .unwrap();
    assert_eq!((created.comments_total, cached()), (Some(34), Some(34)));
    let page = open()
        .get("o/r", 7, Some("after-post"), false)
        .await
        .unwrap();
    assert_eq!((page.comments_total, cached()), (None, Some(34)));
    let reopened = open().get("o/r", 7, None, true).await.unwrap();
    assert_eq!((reopened.comments_total, cached()), (Some(34), Some(34)));
}

#[tokio::test]
async fn long_thread_tally_is_shared_by_feed_detail_and_post_without_recounting_scroll_pages() {
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let fail = Arc::new(AtomicBool::new(false));
    let followup_fails = fail.clone();
    let posted = AtomicBool::new(false);
    let server = serve(move |req| {
        if req.contains("addDiscussionComment") {
            posted.store(true, Ordering::Relaxed);
        }
        let count = if posted.load(Ordering::Relaxed) { 102 } else { 101 };
        let nodes = (1..=100).map(|i| json!({"id": format!("DC_{i}"),"replies":{"totalCount":0}})).collect::<Vec<_>>();
        let first = json!({"totalCount":count, "nodes":nodes, "pageInfo":{"hasNextPage":true,"endCursor":"tally-100"}});
        let data = if req.contains("LaunchpadTally") {
            assert!(req.contains("tally-100"));
            assert!(!req.contains("scroll-30"));
            if followup_fails.load(Ordering::Relaxed) {
                return Reply::status("429 Too Many Requests");
            }
            let last = (101..=count).map(|i| json!({"id":format!("DC_{i}"), "replies":{"totalCount":u64::from(i==101)}})).collect::<Vec<_>>();
            json!({"node":{"id":"D_1","comments":{"totalCount":count,"nodes":last,
                "pageInfo":{"hasNextPage":false,"endCursor":null}}}})
        } else if req.contains("addDiscussionComment") {
            json!({"addDiscussionComment":{"comment":{"id":"DC_102","body":"hi","discussion":{"id":"D_1","comments":first}}}})
        } else if req.contains("d0: repository") {
            json!({"d0":{"discussion":{"id":"D_1","upvoteCount":4,"viewerCanUpvote":true,
                    "viewerHasUpvoted":true,"comments":first}}})
        } else {
            json!({"repository":{"discussion":{"id":"D_1","number":7,"viewerCanUpvote":true,
                "upvoteCount":4,"viewerHasUpvoted":true,"tally":first,
                "comments":{"totalCount":count, "nodes":&nodes[..30],
                    "pageInfo":{"hasNextPage":true,"endCursor":"scroll-30"}}}}})
        };
        Reply::ok(json!({"data":data}).to_string())
    }).await;
    let source = "https://example.com/feed.json";
    let manifest = r#"{"version":1,"items":[{"id":"o/app","name":"App","owner":"o","repo":"app","discussion_repo":"o/r","discussion_number":7,"discussion_comments_count":0}]}"#;
    let db = mem_db();
    db.lock()
        .unwrap()
        .save_launchpad_feed_cache(source, manifest)
        .unwrap();
    let clock = Default::default();
    let tokens = Mutex::new(Some("tok".to_string()));
    let request =
        |pulse| super::social::SocialRequest::begin(&tokens, &clock, Some("tok".to_owned()), pulse);
    let open = || super::discussion::LaunchpadDiscussions {
        db: &db,
        client: client(),
        api_base: &server.base,
        request: request(false),
    };
    let catalog = crate::github::CatalogService::new_empty();
    let pulse = sync_discussions(
        &db,
        &catalog,
        &client(),
        &server.base,
        source,
        request(true),
        true,
    )
    .await
    .unwrap();
    assert_eq!(pulse[0].discussion_comments_count, Some(102));
    let detail = open().get("o/r", 7, None, true).await.unwrap();
    assert_eq!(detail.comments_total, pulse[0].discussion_comments_count);
    assert_eq!(server.hits(), 4);
    open()
        .get("o/r", 7, Some("scroll-30"), false)
        .await
        .unwrap();
    assert_eq!(
        server.hits(),
        5,
        "scrolling must not walk the whole tally again"
    );
    let comment = open()
        .add_comment("o/r", 7, Some("D_1"), "hi", None)
        .await
        .unwrap();
    assert_eq!(comment.comments_total, Some(103));
    fail.store(true, Ordering::Relaxed);
    let partial = open().get("o/r", 7, None, true).await.unwrap();
    assert_eq!(partial.comments_total, Some(103));
    assert_eq!(partial.comments.len(), 30);
    let pulse = sync_discussions(
        &db,
        &catalog,
        &client(),
        &server.base,
        source,
        request(true),
        true,
    )
    .await
    .unwrap();
    assert_eq!(pulse[0].discussion_comments_count, Some(103));
    let manifest = crate::launchpad::parse_manifest(manifest).unwrap();
    let (_, mut items) = crate::launchpad::partition_spotlight_and_recent(&manifest, 0);
    hydrate_entries(&db.lock().unwrap(), &catalog, &mut items, true, 0);
    assert_eq!(items[0].discussion_comments_count, Some(103));
    assert_eq!(server.hits(), 11);
}

#[tokio::test]
async fn incomplete_tally_clears_impossible_history_and_post_cannot_create_a_count() {
    use serde_json::json;
    let server = serve(|req| {
        let rows = (1..=100).map(|i| json!({"id":format!("DC_{i}"),"replies":{"totalCount":0}})).collect::<Vec<_>>();
        let tally = json!({"totalCount":101,"nodes":rows,"pageInfo":{"hasNextPage":true,"endCursor":"after-100"}});
        let data = if req.contains("LaunchpadTally") {
            return Reply::status("429 Too Many Requests");
        } else if req.contains("addDiscussionComment") {
            json!({"addDiscussionComment":{"comment":{"id":"DC_102","body":"hi","discussion":{"id":"D_1","comments":tally}}}})
        } else if req.contains("d0: repository") {
            json!({"d0":{"discussion":{"id":"D_1","upvoteCount":4,"viewerCanUpvote":true,"viewerHasUpvoted":true,"comments":tally}}})
        } else {
            json!({"repository":{"discussion":{"id":"D_1","number":7,"viewerCanUpvote":true,
                "upvoteCount":4,"viewerHasUpvoted":true,"tally":tally,
                "comments":{"totalCount":101, "nodes":&rows[..30],"pageInfo":{"hasNextPage":true,"endCursor":"scroll"}}}}})
        };
        Reply::ok(json!({"data":data}).to_string())
    }).await;
    let source = "https://example.com/feed.json";
    for old in [0, 7] {
        let manifest = json!({"version":1,"items":[{"id":"o/app","name":"App","owner":"o","repo":"app","discussion_repo":"o/r","discussion_number":7,"discussion_comments_count":old}]}).to_string();
        let db = mem_db();
        db.lock()
            .unwrap()
            .save_launchpad_feed_cache(source, &manifest)
            .unwrap();
        let clock = Default::default();
        let tokens = Mutex::new(Some("tok".to_string()));
        let request = |pulse| {
            super::social::SocialRequest::begin(&tokens, &clock, Some("tok".to_owned()), pulse)
        };
        let open = || super::discussion::LaunchpadDiscussions {
            db: &db,
            client: client(),
            api_base: &server.base,
            request: request(false),
        };
        let catalog = crate::github::CatalogService::new_empty();
        let pulse = sync_discussions(
            &db,
            &catalog,
            &client(),
            &server.base,
            source,
            request(true),
            true,
        )
        .await
        .unwrap();
        assert!(pulse[0].comments_unavailable);
        assert_eq!(pulse[0].discussion_comments_count, None);
        let first = open().get("o/r", 7, None, true).await.unwrap();
        assert_eq!((first.comments.len(), first.comments_total), (30, None));
        let created = open()
            .add_comment("o/r", 7, Some("D_1"), "hi", None)
            .await
            .unwrap();
        assert_eq!(created.comments_total, None);
        let guard = db.lock().unwrap();
        assert_eq!(
            guard
                .get_launchpad_discussion_state("o/r", 7)
                .unwrap()
                .unwrap()
                .comments_count,
            None
        );
        let manifest = crate::launchpad::parse_manifest(&manifest).unwrap();
        let (_, mut items) = crate::launchpad::partition_spotlight_and_recent(&manifest, 0);
        hydrate_entries(&guard, &catalog, &mut items, true, 0);
        assert_eq!(items[0].discussion_comments_count, None);
    }
}
