use super::*;
use crate::{
    github::catalog_service::{CatalogSnapshot, CatalogVia},
    runtime::BootstrapOptions,
    services::tests::sample_item,
    test_support::{serve, serve_concurrent, Reply, TestServer},
};
use serde_json::json;
use std::time::Duration;
use tokio::sync::Notify;
use yezi_model::runtime_policy::DEFAULT_CATALOG_SOURCE_URL as OFFICIAL;

const APP: &str = "acme/tool";
const REPO: &str = "builds/release";
const PACKAGE: &str = "org.yezi.fixture";
const FILE: &str = "Tool-universal.apk";

fn device() -> AndroidDevice {
    AndroidDevice {
        system_version: "16".into(),
        abis: vec!["x86_64".into()],
    }
}

fn sources(server: &TestServer) -> DetailSources<'_> {
    DetailSources {
        github_api_base: Some(&server.base),
        forge: None,
    }
}

impl CoreRuntime {
    async fn check_from(&self, device: AndroidDevice, sources: DetailSources<'_>) -> Result<()> {
        self.check_after(async { Ok(device) }, sources, async { Ok(()) })
            .await
    }
}

fn publish(rt: &CoreRuntime, repo: &str) {
    publish_with_package(rt, repo, PACKAGE)
}

fn publish_with_package(rt: &CoreRuntime, repo: &str, package: &str) {
    let items = [
        (APP, package),
        ("acme/other", "org.yezi.other"),
        ("acme/new", "org.yezi.new"),
    ]
    .into_iter()
    .map(|(id, name)| {
        let mut item = sample_item(id);
        item.description = "Fixture".into();
        item.homepage = Some("https://fixture.invalid".into());
        item.platforms.push("android".into());
        item.identifiers
            .insert("android".into(), vec![name.to_owned()]);
        item.release_repo = (id == APP).then(|| repo.to_owned());
        item
    })
    .collect();
    let db = rt.state.db().unwrap();
    let snapshot = CatalogSnapshot {
        url: OFFICIAL.into(),
        items,
        etag: None,
        via: CatalogVia::Direct,
    };
    db.with_immediate_transaction(|| {
        rt.state
            .catalog
            .reconcile_sources(&db, Some(OFFICIAL), &[], &[snapshot])
    })
    .unwrap();
    rt.state.catalog.sync_from_db(&db).unwrap();
}

fn runtime(dir: &tempfile::TempDir) -> Arc<CoreRuntime> {
    let rt = CoreRuntime::bootstrap(BootstrapOptions::isolated(dir.path())).unwrap();
    publish(&rt, REPO);
    let mut row = inventory::fixture(APP, PACKAGE);
    row.release_repo = REPO.to_owned();
    save(&rt.state, &row).unwrap();
    rt
}

fn item(rt: &CoreRuntime, id: &str) -> Managed {
    managed(&rt.state)
        .unwrap()
        .into_iter()
        .find(|m| m.app_id == id)
        .unwrap()
}

fn expect(rt: &CoreRuntime, id: &str, status: &str, version: Option<&str>) {
    let check = item(rt, id).update.unwrap();
    assert_eq!(
        serde_json::to_value(check.status).unwrap(),
        status,
        "{id}: {check:?}"
    );
    assert_eq!(check.version.as_deref(), version);
}

fn release(tag: &str, name: &str) -> Reply {
    Reply::ok(json!({"id":7,"tag_name":tag,"assets":[{
        "id": 8, "name":name,"size":5_123_456,
        "browser_download_url":format!("https://github.com/{REPO}/releases/download/{tag}/{name}")
    }]}).to_string()).header("etag", tag)
}

#[tokio::test]
async fn partial_failure_and_no_candidate_keep_last_trusted_tag_and_never_fetch_files() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let mut other = inventory::fixture("acme/other", "org.yezi.other");
    other.version.clear();
    other.origin = inventory::Origin::Manual;
    other.version_name = Some("v2".into());
    save(&rt.state, &other).unwrap();
    let fresh = serve(|_| release("v2", FILE)).await;
    rt.check_from(device(), sources(&fresh)).await.unwrap();
    expect(&rt, APP, "found", Some("v2"));
    expect(&rt, "acme/other", "found", Some("v2"));
    let partial = serve(|request| {
        if request.contains("/repos/builds/release/") {
            release("v3", FILE)
        } else {
            Reply::status("403 Forbidden")
        }
    })
    .await;
    rt.check_from(device(), sources(&partial)).await.unwrap();
    expect(&rt, APP, "found", Some("v3"));
    expect(&rt, "acme/other", "failed", Some("v2"));
    let absent = serve(|_| release("v4", "Tool-arm64-v8a.apk")).await;
    rt.check_from(device(), sources(&absent)).await.unwrap();
    expect(&rt, APP, "no_candidate", Some("v3"));
    expect(&rt, "acme/other", "no_candidate", Some("v2"));
    for server in [&fresh, &partial, &absent] {
        for req in server.requests() {
            assert!(
                req.starts_with("GET /repos/builds/release/releases/latest ")
                    || req.starts_with("GET /repos/acme/other/releases/latest "),
                "{}",
                req.lines().next().unwrap()
            );
            assert!(!req.contains("org.yezi"));
            assert!(!req.contains("/acme/new"));
        }
    }
    assert!(rt.apk_downloads().await.unwrap().tasks.is_empty());
    assert!(rt
        .state
        .db()
        .unwrap()
        .get_app_detail(APP, None)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn rules_etag_restart_and_query_limits_apply_before_and_after_http() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let mut other = inventory::fixture("acme/other", "org.yezi.other");
    other.visibility = inventory::Visibility::Restricted;
    save(&rt.state, &other).unwrap();
    let api = serve(|req| {
        if req.to_lowercase().contains("if-none-match: v2") {
            Reply::status("304 Not Modified")
        } else {
            release("v2", FILE)
        }
    })
    .await;
    rt.state.db().unwrap().set_frozen_status(APP, true).unwrap();
    rt.check_from(device(), sources(&api)).await.unwrap();
    assert_eq!(api.hits(), 0);
    expect(&rt, APP, "frozen", None);
    rt.state
        .db()
        .unwrap()
        .set_frozen_status(APP, false)
        .unwrap();
    rt.state
        .db()
        .unwrap()
        .set_skip_version(APP, Some("2"))
        .unwrap();
    rt.check_from(device(), sources(&api)).await.unwrap();
    expect(&rt, APP, "skipped", Some("v2"));
    rt.state.db().unwrap().set_skip_version(APP, None).unwrap();
    rt.check_from(device(), sources(&api)).await.unwrap();
    expect(&rt, APP, "found", Some("v2"));
    assert_eq!(api.hits(), 2);
    assert!(api.requests()[1]
        .to_lowercase()
        .contains("if-none-match: v2"));
    drop(rt);
    let reopened = CoreRuntime::bootstrap(BootstrapOptions::isolated(dir.path())).unwrap();
    expect(&reopened, APP, "found", Some("v2"));
    assert_eq!(api.hits(), 2);
    assert!(item(&reopened, "acme/other").update.is_none());
}

async fn slow() -> (TestServer, Arc<Notify>) {
    let gate = Arc::new(Notify::new());
    let wait = gate.clone();
    let server = serve_concurrent(move |_| {
        let wait = wait.clone();
        async move {
            wait.notified().await;
            release("late", FILE)
        }
    })
    .await;
    (server, gate)
}

async fn started(server: &TestServer) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while server.hits() == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn superseded_batch_and_replaced_installation_cannot_write_old_results() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let fast = serve(|_| release("v3", FILE)).await;
    let (server, gate) = slow().await;
    let (first, ()) = tokio::join!(rt.check_from(device(), sources(&server)), async {
        started(&server).await;
        rt.check_from(device(), sources(&fast)).await.unwrap();
        gate.notify_one();
    });
    first.unwrap();
    expect(&rt, APP, "found", Some("v3"));
    assert_eq!(
        rt.state
            .db()
            .unwrap()
            .release_evidence(APP)
            .unwrap()
            .unwrap()
            .tag
            .as_deref(),
        Some("v3")
    );

    let (server, gate) = slow().await;
    let (check, ()) = tokio::join!(rt.check_from(device(), sources(&server)), async {
        started(&server).await;
        let mut replacement = item(&rt, APP);
        replacement.id = "replacement".into();
        replacement.update = None;
        save(&rt.state, &replacement).unwrap();
        gate.notify_one();
    });
    check.unwrap();
    assert!(item(&rt, APP).update.is_none());
}

#[tokio::test]
async fn changed_release_source_requires_review_and_does_not_reuse_previous_tag() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let fresh = serve(|_| release("v2", FILE)).await;
    rt.check_from(device(), sources(&fresh)).await.unwrap();
    let (server, gate) = slow().await;
    let (check, ()) = tokio::join!(rt.check_from(device(), sources(&server)), async {
        started(&server).await;
        publish(&rt, "changed/repo");
        gate.notify_one();
    });
    check.unwrap();
    expect(&rt, APP, "source_changed", Some("v2"));
    rt.check_from(device(), sources(&fresh)).await.unwrap();
    assert_eq!(fresh.hits(), 1);
    assert_eq!(item(&rt, APP).release_repo, REPO);
    assert_eq!(item(&rt, APP).update.unwrap().release_repo, "changed/repo");
    assert!(rt
        .state
        .db()
        .unwrap()
        .release_evidence(APP)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn authenticated_release_queries_use_only_repository_coordinates_and_complete_assets() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    *rt.state.github_token.lock().unwrap() = Some("fixture".into());
    for (more, status) in [(false, "found"), (true, "failed")] {
        let api = serve_concurrent(move |_| async move {
            Reply::ok(
                json!({"data":{"r0":{"isPrivate":false,"latestRelease":{
                    "id":"rel","tagName":"v3","publishedAt":null,
                    "releaseAssets":{"pageInfo":{"hasNextPage":more},"nodes":[
                        {"name":FILE,"id":"a","size":4_000_000,"digest":null}
                    ]}
                }}}})
                .to_string(),
            )
        })
        .await;
        rt.check_from(device(), sources(&api)).await.unwrap();
        expect(&rt, APP, status, Some("v3"));
        assert_eq!(api.hits(), 1);
        let request = &api.requests()[0];
        assert!(request.starts_with("POST /graphql "));
        assert!(
            request.contains("builds")
                && request.contains("releaseAssets")
                && request.contains("size")
        );
        assert!(
            !request.contains(PACKAGE)
                && !request.contains("signer")
                && !request.contains("x86_64")
        );
    }
}

#[tokio::test]
async fn a_republished_tag_is_a_review_hint_and_never_a_version_code() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let api = serve(|_| release("v1", FILE)).await;
    for (id, status) in [
        (None, "current"),
        (Some("7"), "current"),
        (Some("8"), "found"),
    ] {
        let mut row = item(&rt, APP);
        row.release_id = id.map(str::to_owned);
        save(&rt.state, &row).unwrap();
        rt.check_from(device(), sources(&api)).await.unwrap();
        expect(&rt, APP, status, Some("v1"));
        let after = item(&rt, APP);
        assert_eq!(after.release_id.as_deref(), id);
        assert_eq!(after.version_code, 1);
    }
}

#[tokio::test]
async fn a_rule_changed_in_flight_takes_effect_before_publication() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let (server, gate) = slow().await;
    let (check, ()) = tokio::join!(rt.check_from(device(), sources(&server)), async {
        started(&server).await;
        rt.state.db().unwrap().set_frozen_status(APP, true).unwrap();
        gate.notify_one();
    });
    check.unwrap();
    expect(&rt, APP, "frozen", None);
}

#[tokio::test]
async fn old_inventory_finishing_last_does_not_trigger_a_second_batch() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let old = serve(|_| release("late", FILE)).await;
    let next = serve(|_| release("v2", FILE)).await;
    let entered = Notify::new();
    let resume = Notify::new();
    let (first, ()) = tokio::join!(
        rt.check_after(async { Ok(device()) }, sources(&old), async {
            entered.notify_one();
            resume.notified().await;
            Ok(())
        }),
        async {
            entered.notified().await;
            rt.check_from(device(), sources(&next)).await.unwrap();
            resume.notify_one();
        }
    );
    first.unwrap();
    assert_eq!(old.hits(), 0);
    assert_eq!(next.hits(), 1);
    expect(&rt, APP, "found", Some("v2"));
}

#[tokio::test]
async fn offline_snapshot_rechecks_frozen_skipped_and_changed_package_mapping() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let api = serve(|_| release("v2", FILE)).await;
    rt.check_from(device(), sources(&api)).await.unwrap();
    let snapshot = || {
        Registry::access(&rt.state, |r| {
            Ok(serde_json::to_value(install::snapshot(&rt.state, r)?).unwrap())
        })
        .unwrap()
    };
    rt.state.db().unwrap().set_frozen_status(APP, true).unwrap();
    let frozen = snapshot();
    assert_eq!(frozen["installed"][0]["update"]["status"], "frozen");
    rt.state
        .db()
        .unwrap()
        .set_frozen_status(APP, false)
        .unwrap();
    rt.state
        .db()
        .unwrap()
        .set_skip_version(APP, Some("2"))
        .unwrap();
    assert_eq!(snapshot()["installed"][0]["update"]["status"], "skipped");
    rt.state.db().unwrap().set_skip_version(APP, None).unwrap();
    assert_eq!(snapshot()["installed"][0]["update"]["status"], "found");
    publish_with_package(&rt, REPO, "org.yezi.other");
    let changed = snapshot();
    assert_eq!(changed["installed"][0]["update"]["status"], "failed");
    assert_eq!(changed["installed"][0]["update"]["version"], "v2");
    assert_eq!(snapshot(), changed);
    assert_eq!(api.hits(), 1);
}

#[tokio::test]
async fn rate_limit_preserves_last_tag_and_reports_why_it_is_not_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let fresh = serve(|_| release("v2", FILE)).await;
    rt.check_from(device(), sources(&fresh)).await.unwrap();
    let api = serve(|_| Reply::status("429 Too Many Requests")).await;
    rt.check_from(device(), sources(&api)).await.unwrap();
    expect(&rt, APP, "rate_limited", Some("v2"));
}
