use super::*;
use crate::db::{Database, RepoCardUpsert};
use crate::forge::{ForgeReleaseInfo, ForgeRepoInfo};
use crate::models::{AppSummary, ReleaseAsset};
use crate::test_support::{serve, Reply};
use futures_util::future::BoxFuture;
use std::sync::{Arc, Mutex};

fn test_state() -> crate::TestCatalogHost {
    crate::TestCatalogHost::test_with(
        Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
    )
}

fn github(base: &str) -> DetailSources<'_> {
    DetailSources {
        github_api_base: Some(base),
        forge: None,
    }
}

fn core(id: &str, owner: &str, repo: &str, forge: &str, host: &str) -> AppCore {
    AppCore {
        id: id.to_string(),
        name: repo.to_string(),
        description_en: None,
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: String::new(),
        icon_bg: crate::github::http::DEFAULT_ICON_BG.to_string(),
        description: "Real tool".to_string(),
        stars: 7,
        forks: 3,
        license: "MIT".to_string(),
        latest_version: "v1.0.0".to_string(),
        category: "external".to_string(),
        category_name: "跨平台开源".to_string(),
        is_verified: false,
        forge: Some(forge.to_string()),
        forge_host: Some(host.to_string()),
        homepage: None,
        platforms: vec!["windows".to_string()],
        is_cataloged: None,
        source: None,
        status: None,
        added_at: None,
        released_at: None,
        alternatives: Vec::new(),
    }
}

fn asset(name: &str, url: &str) -> ReleaseAsset {
    let (kind, os, arch) = crate::release_assets::classify_asset_fields(name);
    ReleaseAsset {
        upstream_id: None,
        name: name.to_string(),
        download_url: url.to_string(),
        size_bytes: 20_000_000,
        sha256: None,
        os,
        arch,
        kind,
        recommended: false,
        actions: None,
    }
}

fn detail(id: &str, owner: &str, repo: &str) -> AppDetail {
    AppDetail {
        release_target: None,
        release: None,
        core: core(id, owner, repo, "github", "github.com"),
        changelog: "## v1.0.0".to_string(),
        readme_markdown: "# Readme".to_string(),
        readme_variants: None,
        releases: vec![asset("app-setup.exe", "https://example.com/app-setup.exe")],
        cached_at: None,
        is_stale: None,
        is_private: false,
    }
}

fn current_detail(id: &str, owner: &str, repo: &str) -> AppDetail {
    let mut current = detail(id, owner, repo);
    current.release = Some(crate::models::ReleaseRecord {
        apk_checksums: None,
        repo: id.into(),
        id: Some("1".into()),
        page: None,
        date: None,
        asset_count: None,
        asset_ids: Default::default(),
        status: crate::models::ReleaseStatus::Available,
    });
    current
}

fn card(id: &str, platforms: &[&str], confirmed_other: bool) -> RepoCardUpsert {
    let (owner, repo) = id.split_once('/').unwrap();
    let mut c = core(id, owner, repo, "github", "github.com");
    c.platforms = platforms.iter().map(|p| p.to_string()).collect();
    c.is_cataloged = Some(false);
    RepoCardUpsert {
        summary: AppSummary { core: c },
        confirmed_other,
        is_private: Some(false),
    }
}

fn catalog_item(id: &str, platforms: &[&str]) -> crate::github::CatalogItem {
    let (owner, repo) = id.split_once('/').unwrap();
    crate::github::CatalogItem {
        release_repo: None,
        id: id.to_string(),
        name: "精选".to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: "精选简介".to_string(),
        description_en: None,
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: vec![],
        alternatives: Vec::new(),
        default_version: "v9.0.0".to_string(),
        added_at: None,
        released_at: None,
        license: "MIT".to_string(),
        stars: 1,
        forks: 1,
        is_verified: true,
        homepage: None,
        platforms: platforms.iter().map(|p| p.to_string()).collect(),
        identifiers: Default::default(),
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
    }
}

/// 多源 forge mock adapter：按构造结果回放 repo / latest release。
struct MockForge {
    repo: Result<ForgeRepoInfo, FetchFailure>,
    release: Result<ForgeReleaseInfo, FetchFailure>,
}

impl MockForge {
    fn ok(assets: Vec<ReleaseAsset>) -> Self {
        Self {
            repo: Ok(ForgeRepoInfo::from_counts(
                "FreeTube".to_string(),
                Some("Private YouTube client".to_string()),
                Some(12),
                Some(2),
                None,
                Some("main".to_string()),
                None,
            )),
            release: Ok(ForgeReleaseInfo {
                tag_name: "v0.22.0".to_string(),
                name: None,
                body: Some("notes".to_string()),
                published_at: Some("2026-11-13T00:00:00Z".to_string()),
                assets,
            }),
        }
    }

    fn offline() -> Self {
        Self {
            repo: Err("connect refused".into()),
            release: Err("connect refused".into()),
        }
    }
}

impl ForgeProvider for MockForge {
    fn fetch_license_files<'a>(
        &'a self,
        _: &'a crate::forge::UniversalRepoCoord,
        _: Option<&'a str>,
        _: crate::forge::LicenseScope<'a>,
    ) -> BoxFuture<'a, Result<crate::forge::LicenseFiles, crate::forge::LicenseReadError>> {
        panic!("detail fetch must not probe license files")
    }

    fn forge_type(&self) -> ForgeType {
        ForgeType::Codeberg
    }

    fn fetch_repo<'a>(
        &'a self,
        _host: &'a str,
        _owner: &'a str,
        _repo: &'a str,
        _token: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ForgeRepoInfo, FetchFailure>> {
        let r = self.repo.clone();
        Box::pin(async move { r })
    }

    fn fetch_latest_release<'a>(
        &'a self,
        _host: &'a str,
        _owner: &'a str,
        _repo: &'a str,
        _token: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ForgeReleaseInfo, FetchFailure>> {
        let r = self.release.clone();
        Box::pin(async move { r })
    }
}

fn forge(mock: &MockForge) -> DetailSources<'_> {
    DetailSources {
        github_api_base: None,
        forge: Some(mock),
    }
}

fn release_json(tag: &str, asset_name: &str) -> String {
    serde_json::json!({
        "tag_name": tag,
        "body": "notes",
        "published_at": "2026-11-13T00:00:00Z",
        "assets": [{
            "name": asset_name,
            "size": 20_000_000,
            "browser_download_url": format!("https://github.com/o/r/releases/download/{tag}/{asset_name}"),
        }],
    })
    .to_string()
}

// 完整详情

#[tokio::test]
async fn ttl_hit_serves_cached_detail_without_network() {
    let state = test_state();
    state
        .db()
        .unwrap()
        .save_app_detail("acme/tool", &current_detail("acme/tool", "acme", "tool"))
        .unwrap();
    let srv = serve(|_| Reply::status("500 Internal Server Error")).await;

    let hit = resolve_app_detail(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(hit.core.latest_version, "v1.0.0");
    assert_eq!(hit.is_stale, None);
    assert_eq!(hit.core.is_cataloged, Some(false));
    assert_eq!(srv.hits(), 0, "TTL hit must not touch the network");
}

#[tokio::test]
async fn github_304_reuses_cached_detail_and_refreshes_repo_card_in_one_bundle() {
    let state = test_state();
    {
        let db = state.db().unwrap();
        let payload = release_json("v1.0.0", "app-setup.exe").replacen('{', r#"{"id":1,"#, 1);
        let raw: crate::github::models::GitHubReleaseResponse =
            serde_json::from_str(&payload).unwrap();
        let mut same = current_detail("acme/tool", "acme", "tool");
        same.releases[0]
            .download_url
            .clone_from(&raw.assets[0].browser_download_url);
        db.save_app_detail("acme/tool", &same).unwrap();
        db.exec_write("UPDATE app_details SET cached_at = 1", [])
            .unwrap();
        let rel_ep = crate::github::github_latest_release_endpoint("acme", "tool");
        db.save_etag(&rel_ep, "\"rel-1\"", &payload, 1).unwrap();
        let repo_ep = crate::github::github_repo_endpoint("acme", "tool");
        db.save_etag(
            &repo_ep,
            "\"repo-1\"",
            r#"{"name":"tool","stargazers_count":99,"forks_count":4}"#,
            1,
        )
        .unwrap();
    }
    let srv = serve(|_| Reply::status("304 Not Modified")).await;

    let got = resolve_app_detail(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(got.is_stale, None);
    assert_eq!(
        got.changelog, "## v1.0.0",
        "reuse the complete row, not a projection rebuilt from raw notes"
    );
    assert_eq!(got.core.latest_version, "v1.0.0");
    assert_eq!(
        got.core.stars, 99,
        "304 still refreshes stats from cached repo JSON"
    );
    assert_eq!(srv.hits(), 2, "release + repo conditional requests only");
    let reqs = srv.requests().join("\n").to_ascii_lowercase();
    assert!(reqs.contains("if-none-match: \"rel-1\""), "{reqs}");
    assert!(reqs.contains("if-none-match: \"repo-1\""), "{reqs}");

    let db = state.db().unwrap();
    let ttl = detail_ttl_secs(&db).max(60);
    assert!(
        db.get_app_detail("acme/tool", Some(ttl)).unwrap().is_some(),
        "304 reuse refreshes cached_at"
    );
    let card = db.get_repo_card("acme/tool").unwrap().expect("repo card");
    assert_eq!(card.summary.core.stars, 99);
    assert_eq!(card.summary.core.platforms, vec!["windows"]);
}

#[tokio::test]
async fn github_cache_and_304_reclassify_legacy_zip_from_the_confirmed_manifest() {
    let state = test_state();
    let id = "acme/tool";
    let zip = "Tool-x64.zip";
    let setup = "Tool-x64-setup.exe";
    let mut old = current_detail(id, "acme", "tool");
    old.releases = vec![
        asset(zip, "https://example.com/tool.zip"),
        asset(setup, "https://example.com/setup.exe"),
    ];
    assert_eq!(old.releases[0].os, "windows");
    old.releases[0].upstream_id = Some("2".into());
    old.releases[1].upstream_id = Some("3".into());
    old.release.as_mut().unwrap().asset_ids =
        [zip, setup, "Tool-x64.zip.blockmap", "latest-mac.yml"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| (name.to_owned(), (i + 2).to_string()))
            .collect();
    let raw = serde_json::json!({"id":1,"tag_name":"v1.0.0","assets":[
        {"id":2,"name":zip,"size":20_000_000,"browser_download_url":"https://example.com/tool.zip"},
        {"id":3,"name":setup,"size":20_000_000,"browser_download_url":"https://example.com/setup.exe"},
        {"id":4,"name":"Tool-x64.zip.blockmap","size":500,"browser_download_url":"https://example.com/blocks"},
        {"id":5,"name":"latest-mac.yml","size":500,"browser_download_url":"https://example.com/manifest"}
    ]});
    {
        let db = state.db().unwrap();
        db.save_app_detail(id, &old).unwrap();
        db.touch_app_detail(id, 1).unwrap();
        let endpoint = crate::github::github_latest_release_endpoint("acme", "tool");
        db.save_etag(&endpoint, "full", &raw.to_string(), 1)
            .unwrap();
        db.save_etag(
            &crate::github::detail_fetch::projection_etag_key(&endpoint),
            "full",
            "",
            1,
        )
        .unwrap();
    }
    let local = project_from_cache(&state, id, false).unwrap().detail;
    assert_eq!(local.core.platforms, ["windows", "macos"]);
    let server = serve(|_| Reply::status("304 Not Modified")).await;
    let restored = resolve_app_detail(&state, github(&server.base), id, false)
        .await
        .unwrap();
    assert_eq!(restored.is_stale, None);
    assert_eq!(restored.changelog, old.changelog);
    assert_eq!(server.hits(), 2);
    assert_eq!(restored.core.platforms, ["windows", "macos"]);
    assert!(restored
        .releases
        .iter()
        .any(|a| a.name == zip && a.os == "macos"));
}

#[tokio::test]
async fn github_failure_falls_back_to_stale_cache_or_errors() {
    let state = test_state();
    let srv = serve(|_| Reply::status("403 Forbidden")).await;
    // 无旧行：release 与 repo 都失败时仍合成 stale 空详情（不落库）。
    let synthesized = resolve_app_detail(&state, github(&srv.base), "acme/none", true)
        .await
        .unwrap();
    assert_eq!(synthesized.is_stale, Some(true));
    assert!(state
        .db()
        .unwrap()
        .get_app_detail("acme/none", None)
        .unwrap()
        .is_none());

    // 有旧行：强制刷新失败返回旧行并标 stale。
    state
        .db()
        .unwrap()
        .save_app_detail("acme/tool", &detail("acme/tool", "acme", "tool"))
        .unwrap();
    let stale = resolve_app_detail(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(stale.is_stale, Some(true));
    assert_eq!(stale.core.latest_version, "v1.0.0");
}

#[tokio::test]
async fn forge_detail_fills_checksum_manifest_for_both_manifest_names() {
    for manifest in ["checksums.txt", "SHA256SUMS"] {
        let hash = "c".repeat(64);
        let body = format!(
            "{hash}  FreeTube-setup.exe\n{}  *other.zip\n",
            "d".repeat(64)
        );
        let srv = serve(move |req| {
            if req.contains("/dl/manifest ") {
                Reply::ok(body.clone())
            } else {
                Reply::status("404 Not Found")
            }
        })
        .await;
        let mock = MockForge::ok(vec![
            asset(
                "FreeTube-setup.exe",
                &format!("{}/dl/FreeTube-setup.exe", srv.base),
            ),
            asset(manifest, &format!("{}/dl/manifest", srv.base)),
        ]);
        let state = test_state();

        let got = resolve_app_detail(&state, forge(&mock), "codeberg:freetube/freetube", false)
            .await
            .unwrap();
        let exe = got
            .releases
            .iter()
            .find(|a| a.name == "FreeTube-setup.exe")
            .unwrap();
        assert_eq!(exe.sha256.as_deref(), Some(hash.as_str()), "{manifest}");
        assert_eq!(got.core.forge.as_deref(), Some("codeberg"));
        assert_eq!(got.core.latest_version, "v0.22.0");
        assert_eq!(srv.hits(), 1, "only the manifest is downloaded");

        let db = state.db().unwrap();
        let stored = db
            .get_app_detail("codeberg:freetube/freetube", None)
            .unwrap()
            .expect("persisted");
        assert!(stored.releases.iter().any(|a| a.sha256.is_some()));
        assert!(db
            .get_repo_card("codeberg:freetube/freetube")
            .unwrap()
            .is_some());
    }
}

#[tokio::test]
async fn forge_detail_failure_returns_stale_cache_or_error() {
    let state = test_state();
    let offline = MockForge::offline();
    assert!(
        resolve_app_detail(&state, forge(&offline), "codeberg:o/r", true)
            .await
            .is_err()
    );

    let mut old = detail("codeberg:o/r", "o", "r");
    old.core.forge = Some("codeberg".to_string());
    old.core.forge_host = Some("codeberg.org".to_string());
    state
        .db()
        .unwrap()
        .save_app_detail("codeberg:o/r", &old)
        .unwrap();
    let stale = resolve_app_detail(&state, forge(&offline), "codeberg:o/r", true)
        .await
        .unwrap();
    assert_eq!(stale.is_stale, Some(true));
    assert_eq!(stale.core.latest_version, "v1.0.0");
}

#[test]
fn persist_gate_only_stale_skips_fresh_true_empty_persists() {
    assert!(should_skip_persist(Some(true)));
    assert!(!should_skip_persist(None));
    assert!(!should_skip_persist(Some(false)));
}

fn legacy_archive_fixture(id: &str) -> (AppDetail, serde_json::Value) {
    let archive = "tool-x86_64.AppImage.tar";
    let mut old = current_detail(id, "acme", "tool");
    old.releases[0].upstream_id = Some("2".into());
    old.release.as_mut().unwrap().asset_ids = [
        ("app-setup.exe".to_string(), "2".to_string()),
        (archive.to_string(), "3".to_string()),
    ]
    .into_iter()
    .collect();
    let raw = serde_json::json!({"id": 1, "tag_name": "v1.0.0", "assets":[
        {"id":2,"name":"app-setup.exe", "size":20_000_000, "browser_download_url":"https://example.com/app-setup.exe"},
        {"id":3,"name":archive, "size":8_000_000, "browser_download_url":"https://example.com/tool.tar"}
    ]});
    (old, raw)
}

#[test]
fn legacy_release_can_drop_symbols_and_restore_an_archive_together() {
    let state = test_state();
    let id = "acme/tool";
    let (mut old, mut raw) = legacy_archive_fixture(id);
    let name = "Tool-windows-x64-symbols.zip";
    let mut symbols = asset(name, "https://example.com/symbols.zip");
    symbols.upstream_id = Some("4".into());
    old.release
        .as_mut()
        .unwrap()
        .asset_ids
        .insert(name.into(), "4".into());
    raw["assets"].as_array_mut().unwrap().push(serde_json::json!({
        "id":4, "name":name, "size":symbols.size_bytes, "browser_download_url":symbols.download_url
    }));
    old.releases.push(symbols);
    let db = state.db().unwrap();
    db.save_app_detail(id, &old).unwrap();
    let endpoint = crate::github::github_latest_release_endpoint("acme", "tool");
    let marker = crate::github::detail_fetch::projection_etag_key(&endpoint);
    db.save_etag(&marker, "full", "", 1).unwrap();
    let read = |raw: &serde_json::Value| {
        db.save_etag(&endpoint, "full", &raw.to_string(), 1)
            .unwrap();
        DetailRepository::project_detail(&db, state.catalog(), id, None, false).unwrap()
    };
    let detail = read(&raw);
    assert_eq!(detail.core.platforms, ["windows", "linux"]);
    assert_eq!(detail.releases.len(), 2);
    assert!(!detail.releases.iter().any(|a| a.name == name));
    raw["assets"][2]["size"] = 99.into();
    assert_eq!(read(&raw).core.platforms, ["windows"]);
}

#[tokio::test]
async fn cached_projection_recovers_filtered_archives_only_from_the_same_full_release() {
    let state = test_state();
    let id = "acme/tool";
    let archive = "tool-x86_64.AppImage.tar";
    let (mut old, raw) = legacy_archive_fixture(id);
    state.db().unwrap().save_app_detail(id, &old).unwrap();
    let endpoint = crate::github::github_latest_release_endpoint("acme", "tool");
    let marker = crate::github::detail_fetch::projection_etag_key(&endpoint);
    let read = || project_from_cache(&state, id, false).unwrap().detail;
    let cache_payload = |etag: &str, payload: &serde_json::Value| {
        state
            .db()
            .unwrap()
            .save_etag(&endpoint, etag, &payload.to_string(), 1)
            .unwrap();
    };
    assert_eq!(read().releases.len(), 1);
    state
        .db()
        .unwrap()
        .save_etag(&marker, "full", "", 1)
        .unwrap();
    cache_payload("other", &raw);
    assert_eq!(read().releases.len(), 1);
    let mut renamed = raw.clone();
    renamed["assets"][1]["id"] = 4.into();
    cache_payload("full", &renamed);
    assert_eq!(read().releases.len(), 1);
    let mut conflict = raw.clone();
    conflict["assets"][0]["size"] = 99.into();
    cache_payload("full", &conflict);
    assert_eq!(read().releases.len(), 1);
    cache_payload("full", &raw);
    for ttl in [false, true] {
        let restored = project_from_cache(&state, id, ttl).unwrap().detail;
        assert_eq!(restored.core.platforms, ["windows", "linux"]);
        assert!(restored.releases.iter().any(|a| a.name == archive
            && a.kind == "portable_tarball"
            && a.size_bytes == 8_000_000));
    }
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_app_detail(id, None)
            .unwrap()
            .unwrap()
            .releases
            .len(),
        1
    );
    let server = serve(|_| Reply::status("503 Service Unavailable")).await;
    let lite = resolve_platforms_lite(&state, github(&server.base), id, false)
        .await
        .unwrap();
    let summaries = DetailRepository::cached_detail_summaries_without_icon(
        &state.db().unwrap(),
        &[id.into(), "acme/missing".into(), id.into()],
        false,
        Some(state.catalog()),
    );
    assert!(summaries[1].is_none());
    let summary = |i: usize| summaries[i].as_ref().unwrap().core.platforms.as_slice();
    assert_eq!(
        [lite.platforms.as_slice(), summary(0), summary(2)],
        [["windows", "linux"]; 3]
    );
    assert_eq!(server.hits(), 0);
    state.db().unwrap().touch_app_detail(id, 1).unwrap();
    let stale = resolve_app_detail(&state, github(&server.base), id, false)
        .await
        .unwrap();
    assert_eq!(stale.is_stale, Some(true));
    assert_eq!(stale.core.platforms, ["windows", "linux"]);
    assert!(stale.releases.iter().any(|a| a.name == archive));

    let mut protected = raw.clone();
    protected["assets"].as_array_mut().unwrap().push(serde_json::json!(
        {"id":4,"name":"SHA256SUMS", "size":250, "browser_download_url":"https://example.com/SHA256SUMS"}
    ));
    old.release
        .as_mut()
        .unwrap()
        .asset_ids
        .insert("SHA256SUMS".into(), "4".into());
    state.db().unwrap().save_app_detail(id, &old).unwrap();
    cache_payload("full", &protected);
    assert_eq!(read().releases.len(), 1);
}

#[test]
fn prefetch_reads_all_three_detail_etags() {
    let db = Database::open_in_memory().unwrap();
    let rel = crate::github::github_latest_release_endpoint("o", "r");
    let readme = crate::github::github_readme_endpoint("o", "r");
    db.save_etag(&rel, "e1", "p1", 1).unwrap();
    db.save_etag(&readme, "e3", "p3", 1).unwrap();
    let got = prefetch_detail_etags(&db, "o", "r", "o", "r").unwrap();
    assert_eq!(got.release_etag.as_deref(), Some("e1"));
    assert_eq!(got.release_payload.as_deref(), Some("p1"));
    assert_eq!(got.repo_etag, None);
    assert_eq!(got.repo_payload, None);
    assert_eq!(got.readme_etag.as_deref(), Some("e3"));
    assert_eq!(got.readme_payload.as_deref(), Some("p3"));
}

// platforms-lite

#[tokio::test]
async fn platforms_lite_github_fresh_404_and_offline_states() {
    // Fresh 200：推导平台、写 ETag、未收录富卡写平台与 tag。
    let state = test_state();
    let srv =
        serve(|_| Reply::ok(release_json("v2.0.0", "tool-setup.exe")).header("etag", "\"r2\""))
            .await;
    let lite = resolve_platforms_lite(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(lite.platforms, vec!["windows"]);
    assert!(!lite.from_cache);
    assert_eq!(lite.is_stale, None);
    {
        let db = state.db().unwrap();
        let card = db
            .get_repo_card_platform_state("acme/tool")
            .unwrap()
            .unwrap();
        assert_eq!(card.platforms, vec!["windows"]);
        assert!(!card.confirmed_other);
        let rel_ep = crate::github::github_latest_release_endpoint("acme", "tool");
        assert_eq!(db.get_etag(&rel_ep).unwrap().as_deref(), Some("\"r2\""));
    }
    // 再次请求命中 12h 富卡快径，零网络。
    let again = resolve_platforms_lite(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert!(again.from_cache);
    assert_eq!(srv.hits(), 1);

    // 已知仓库 404 = 零发布：确认 Other。
    let srv404 = serve(|_| Reply::status("404 Not Found")).await;
    state
        .db()
        .unwrap()
        .upsert_repo_cards_batch(&[card("acme/zero", &[], false)])
        .unwrap();
    let zero = resolve_platforms_lite(&state, github(&srv404.base), "acme/zero", true)
        .await
        .unwrap();
    assert!(zero.platforms.is_empty());
    assert_eq!(zero.is_stale, None);
    assert!(
        state
            .db()
            .unwrap()
            .get_repo_card_platform_state("acme/zero")
            .unwrap()
            .unwrap()
            .confirmed_other
    );

    // 未知仓库失败且无缓存：stale 空结果，不写富卡。
    let srv403 = serve(|_| Reply::status("403 Forbidden")).await;
    let offline = resolve_platforms_lite(&state, github(&srv403.base), "acme/ghost", false)
        .await
        .unwrap();
    assert!(offline.platforms.is_empty());
    assert_eq!(offline.is_stale, Some(true));
    assert!(state
        .db()
        .unwrap()
        .get_repo_card_platform_state("acme/ghost")
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn rest_empty_release_clears_old_platforms_even_at_the_same_tag() {
    let state = test_state();
    let id = "acme/tool";
    state
        .db()
        .unwrap()
        .upsert_repo_cards_batch(&[card(id, &["windows"], false)])
        .unwrap();
    state
        .db()
        .unwrap()
        .save_app_detail(id, &detail(id, "acme", "tool"))
        .unwrap();
    let srv =
        serve(|_| Reply::ok(r#"{"tag_name":"v1.0.0","assets":[]}"#).header("etag", "new")).await;
    for force in [true, false] {
        let row = resolve_platforms_lite(&state, github(&srv.base), id, force)
            .await
            .unwrap();
        assert!(row.platforms.is_empty());
        assert_ne!(row.is_stale, Some(true));
    }
    assert_eq!(srv.hits(), 1);
    let db = state.db().unwrap();
    assert!(
        db.get_repo_card_platform_state(id)
            .unwrap()
            .unwrap()
            .confirmed_other
    );
    assert_eq!(
        db.get_app_detail(id, None).unwrap().unwrap().cached_at,
        Some(0)
    );
}

#[tokio::test]
async fn late_platform_404_cannot_clear_manual_refresh() {
    for with_etag in [true, false] {
        let state = test_state();
        let id = "acme/tool";
        let url = crate::github::github_latest_release_endpoint("acme", "tool");
        state
            .db()
            .unwrap()
            .upsert_repo_cards_batch(&[card(id, &[], false)])
            .unwrap();
        let started = Arc::new(tokio::sync::Notify::new());
        let done = Arc::new(tokio::sync::Notify::new());
        let slow = crate::test_support::serve_concurrent({
            let started = started.clone();
            let done = done.clone();
            move |_| {
                let started = started.clone();
                let done = done.clone();
                async move {
                    started.notify_one();
                    done.notified().await;
                    Reply::status("404 Not Found")
                }
            }
        })
        .await;
        let fresh = serve(move |_| {
            let reply = Reply::ok(release_json("v2", "tool.exe"));
            if with_etag {
                reply.header("etag", "v2")
            } else {
                reply
            }
        })
        .await;
        let mut pending = Box::pin(resolve_platforms_lite(
            &state,
            github(&slow.base),
            id,
            false,
        ));
        tokio::select! {
            result = &mut pending => panic!("expected pending REST probe, got {result:?}"),
            _ = started.notified() => {}
        }
        let result = Box::pin(resolve_platforms_lite(
            &state,
            github(&fresh.base),
            id,
            true,
        ))
        .await
        .unwrap();
        assert_eq!(result.platforms, ["windows"]);
        done.notify_one();
        let late = pending.await;
        let current = Box::pin(resolve_platforms_lite(
            &state,
            github(&fresh.base),
            id,
            false,
        ))
        .await
        .unwrap();
        assert!(current.from_cache);
        assert_eq!(current.platforms, ["windows"]);
        assert_eq!(fresh.hits(), 1);
        let db = state.db().unwrap();
        let saved = db.get_repo_card_platform_state(id).unwrap().unwrap();
        assert_eq!(saved.latest_version, "v2");
        assert!(!saved.confirmed_other);
        assert_eq!(
            db.get_etag(&url).unwrap().as_deref(),
            with_etag.then_some("v2")
        );
        assert!(late.unwrap_err().to_string().contains(RELEASE_CACHE_MOVED));
    }
}

#[tokio::test]
async fn late_platform_304_cannot_overwrite_new_release() {
    let state = Arc::new(test_state());
    let id = "acme/tool";
    let url = crate::github::github_latest_release_endpoint("acme", "tool");
    state
        .db()
        .unwrap()
        .save_etag(&url, "v1", &release_json("v1", "tool.dmg"), 1)
        .unwrap();
    let writer = state.clone();
    let srv = serve(move |request| {
        assert!(request.to_ascii_lowercase().contains("if-none-match: v1"));
        let db = writer.db().unwrap();
        db.save_etag(&url, "v2", &release_json("v2", "tool.AppImage"), 2)
            .unwrap();
        db.patch_repo_card_platforms(id, "acme", "tool", &["linux".into()], Some("v2"), false)
            .unwrap();
        Reply::status("304 Not Modified")
    })
    .await;
    let result = resolve_platforms_lite(state.as_ref(), github(&srv.base), id, true).await;
    assert!(result
        .unwrap_err()
        .to_string()
        .contains(RELEASE_CACHE_MOVED));
    let current = state
        .db()
        .unwrap()
        .get_repo_card_platform_state(id)
        .unwrap()
        .unwrap();
    assert_eq!(current.platforms, ["linux"]);
    assert_eq!(current.latest_version, "v2");
}

#[tokio::test]
async fn platforms_lite_github_304_restores_payload_and_touches_detail() {
    let state = test_state();
    {
        let db = state.db().unwrap();
        let rel_ep = crate::github::github_latest_release_endpoint("acme", "mac");
        db.save_etag(&rel_ep, "\"m1\"", &release_json("v3.0.0", "Mac.dmg"), 1)
            .unwrap();
    }
    let srv = serve(|_| Reply::status("304 Not Modified")).await;
    let lite = resolve_platforms_lite(&state, github(&srv.base), "acme/mac", true)
        .await
        .unwrap();
    assert_eq!(lite.platforms, vec!["macos"]);
    assert!(lite.from_cache);
    let card = state
        .db()
        .unwrap()
        .get_repo_card_platform_state("acme/mac")
        .unwrap()
        .unwrap();
    assert_eq!(card.platforms, vec!["macos"]);
}

#[tokio::test]
async fn platforms_lite_forge_writes_back_repo_card_and_catalog_wins() {
    let state = test_state();
    let mock = MockForge::ok(vec![asset(
        "FreeTube.AppImage",
        "https://x/FreeTube.AppImage",
    )]);
    let lite = resolve_platforms_lite(&state, forge(&mock), "codeberg:o/r", false)
        .await
        .unwrap();
    assert_eq!(lite.platforms, vec!["linux"]);
    let card = state
        .db()
        .unwrap()
        .get_repo_card_platform_state("codeberg:o/r")
        .unwrap()
        .unwrap();
    assert_eq!(card.platforms, vec!["linux"]);

    // 收录库非空平台为真值：强制刷新也不触网。
    state
        .catalog
        .update_items(vec![catalog_item("acme/curated", &["macos"])]);
    let offline = MockForge::offline();
    let curated = resolve_platforms_lite(&state, forge(&offline), "acme/curated", true)
        .await
        .unwrap();
    assert_eq!(curated.platforms, vec!["macos"]);
    assert!(curated.from_cache);
}

#[test]
fn platforms_lite_from_cache_prefers_catalog_platforms_over_cached_releases() {
    let state = test_state();
    let mut local_item = catalog_item("demo/app", &["windows", "ios", "android"]);
    state.catalog.set_collected_items(vec![local_item.clone()]);
    let mut cached = detail("demo/app", "demo", "app");
    cached.core.platforms = vec!["windows".to_string()];
    state
        .db()
        .unwrap()
        .save_app_detail("demo/app", &cached)
        .unwrap();

    let lite = platforms_lite_from_cache(&state, "demo/app").expect("cache hit");
    assert_eq!(lite.platforms, vec!["windows", "ios", "android"]);

    // 自收录平台为空 [] 时回退 Release 推导
    local_item.platforms = Vec::new();
    state.catalog.set_collected_items(vec![local_item]);
    let fallback = platforms_lite_from_cache(&state, "demo/app").expect("cache hit");
    assert_eq!(fallback.platforms, vec!["windows"]);
}

#[test]
fn platforms_lite_fast_path_serves_settled_repo_cards_only() {
    let state = test_state();
    state
        .db()
        .unwrap()
        .upsert_repo_cards_batch(&[
            card("acme/other", &[], true),
            card("acme/win", &["windows"], false),
            card("acme/unknown", &[], false),
        ])
        .unwrap();
    let other = platforms_lite_from_cache(&state, "acme/other").expect("confirmed other hit");
    assert!(other.from_cache);
    assert!(other.platforms.is_empty());
    assert_eq!(other.is_stale, None);
    let win = platforms_lite_from_cache(&state, "acme/win").expect("platform hit");
    assert_eq!(win.platforms, vec!["windows"]);
    assert!(platforms_lite_from_cache(&state, "acme/unknown").is_none());

    // 超出 12h 新鲜窗口的卡片不走快径。
    state
        .db()
        .unwrap()
        .exec_write("UPDATE repo_card_cache SET updated_at = 1", [])
        .unwrap();
    assert!(platforms_lite_from_cache(&state, "acme/win").is_none());
}

#[test]
fn lite_write_back_confirms_other_for_uncataloged_only() {
    let state = test_state();
    state
        .catalog
        .update_items(vec![catalog_item("acme/curated", &[])]);
    let db = state.db().unwrap();
    db.with_immediate_transaction(|| {
        assert!(write_back_lite_platforms(
            &state,
            &db,
            "acme/curated",
            "acme",
            "curated",
            &[],
            None
        )?
        .is_none());
        assert!(
            write_back_lite_platforms(&state, &db, "acme/zero", "acme", "zero", &[], None)?
                .is_none()
        );
        Ok(())
    })
    .unwrap();
    assert!(db
        .get_repo_card_platform_state("acme/curated")
        .unwrap()
        .is_none());
    assert!(
        db.get_repo_card_platform_state("acme/zero")
            .unwrap()
            .unwrap()
            .confirmed_other
    );
}

#[test]
fn platforms_lite_stale_row_heals_misclassified_maccy_assets_and_respects_catalog() {
    let catalog = crate::github::CatalogService::new_empty();
    let mut maccy_stale = detail("p0deje/maccy", "p0deje", "Maccy");
    maccy_stale.core.platforms = vec!["windows".to_string()];
    maccy_stale.releases = vec![ReleaseAsset {
        upstream_id: None,
        name: "Maccy.app.zip".to_string(),
        download_url: "https://example.com/Maccy.app.zip".to_string(),
        size_bytes: 5_288_775,
        sha256: None,
        os: "windows".to_string(),
        arch: "universal".to_string(),
        kind: "portable_zip".to_string(),
        recommended: false,
        actions: None,
    }];

    let rel = decide_shallow_release(&EtagGetOutcome::Failed, None, Some(&maccy_stale), None)
        .expect("stale row fallback");
    assert_eq!(rel.source, ShallowSource::StaleRow);
    let platforms =
        resolve_lite_platforms_from_shallow(&catalog, "p0deje/maccy", &rel, Some(&maccy_stale));
    assert_eq!(platforms, vec!["macos".to_string()]);

    // 收录库明确指定非空平台时，stale 自愈仍保持收录库优先
    let mut curated = catalog_item("p0deje/maccy", &["macos", "ios"]);
    curated.repo = "Maccy".to_string();
    catalog.set_collected_items(vec![curated]);
    let with_catalog =
        resolve_lite_platforms_from_shallow(&catalog, "p0deje/maccy", &rel, Some(&maccy_stale));
    assert_eq!(with_catalog, vec!["macos".to_string(), "ios".to_string()]);
}

// 轻量 Release

#[tokio::test]
async fn lightweight_release_without_force_reads_local_tiers_only() {
    let state = test_state();
    let srv = serve(|_| Reply::status("500 Internal Server Error")).await;
    assert!(
        resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", false)
            .await
            .is_err()
    );

    state
        .catalog
        .update_items(vec![catalog_item("acme/tool", &[])]);
    let cat = resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(cat.tag, "v9.0.0");

    state
        .db()
        .unwrap()
        .save_app_detail("acme/tool", &detail("acme/tool", "acme", "tool"))
        .unwrap();
    let row = resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(row.tag, "v1.0.0");
    assert_eq!(row.body, "## v1.0.0");
    assert_eq!(srv.hits(), 0);
}

#[tokio::test]
async fn lightweight_release_force_saves_etag_then_304_touches_detail() {
    let state = test_state();
    let n = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let srv = serve(move |_| {
        if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            Reply::ok(release_json("v2.0.0", "tool-setup.exe")).header("etag", "\"r2\"")
        } else {
            Reply::status("304 Not Modified")
        }
    })
    .await;
    let fresh = resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(fresh.tag, "v2.0.0");
    assert_eq!(fresh.published_at, Some(1_794_528_000));
    assert!(fresh.remote_confirmed);

    {
        let db = state.db().unwrap();
        let mut d = detail("acme/tool", "acme", "tool");
        d.core.latest_version = "v2.0.0".to_string();
        db.save_app_detail("acme/tool", &d).unwrap();
        db.exec_write("UPDATE app_details SET cached_at = 1", [])
            .unwrap();
    }
    let cached = resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(cached.tag, "v2.0.0", "304 restores the cached payload");
    assert!(cached.remote_confirmed);
    let reqs = srv.requests().join("\n").to_ascii_lowercase();
    assert!(reqs.contains("if-none-match: \"r2\""), "{reqs}");
    let db = state.db().unwrap();
    let ttl = detail_ttl_secs(&db).max(60);
    assert!(
        db.get_app_detail("acme/tool", Some(ttl)).unwrap().is_some(),
        "304 touches app_details cached_at"
    );
    drop(db);
    assert_eq!(
        cached_release_published_at(&state, "acme/tool", "v2.0.0"),
        Some(1_794_528_000)
    );
}

#[tokio::test]
async fn lightweight_release_force_uses_forge_adapter_for_non_github() {
    let state = test_state();
    let mock = MockForge::ok(Vec::new());
    let rel = resolve_latest_release_lightweight(&state, forge(&mock), "codeberg:o/r", true)
        .await
        .unwrap();
    assert_eq!(rel.tag, "v0.22.0");
    assert_eq!(rel.body, "notes");
    assert_eq!(rel.published_at, Some(1_794_528_000));
}

#[test]
fn update_check_304_restores_payload_and_falls_back_on_corrupt_cache() {
    let valid_payload = r#"{"tag_name":"v2.4.0","body":"release notes","assets":[]}"#;
    let rel = resolve_update_shallow_with_fallback(
        &EtagGetOutcome::NotModified,
        Some(valid_payload),
        None,
        Some("v1.0.0"),
    )
    .expect("304 with valid cached payload should succeed");
    assert_eq!(rel.source, ShallowSource::Payload);
    assert_eq!(rel.tag, "v2.4.0");
    assert_eq!(rel.body, "release notes");
    assert!(rel.touch);

    // 损坏的 cached_payload 自动降级至 catalog_default_version
    let fallback = resolve_update_shallow_with_fallback(
        &EtagGetOutcome::NotModified,
        Some("{corrupt-json"),
        None,
        Some("v1.8.0"),
    )
    .expect("304 with corrupt payload should fall back to catalog default");
    assert_eq!(fallback.source, ShallowSource::Catalog);
    assert_eq!(fallback.tag, "v1.8.0");

    // 损坏且无兜底时返回 NotModifiedWithoutCache 供上层自愈重试
    let err = resolve_update_shallow_with_fallback(
        &EtagGetOutcome::NotModified,
        Some("{corrupt-json"),
        None,
        None,
    )
    .unwrap_err();
    assert_eq!(
        err,
        ShallowError::Miss(ShallowMiss::NotModifiedWithoutCache)
    );
}

#[test]
fn publish_time_parsed_only_for_matching_tag() {
    let payload = r#"{"tag_name":"v0.101.0","published_at":"2026-11-13T00:00:00Z"}"#;
    assert_eq!(
        release_published_at_from_payload(payload, "v0.101.0"),
        Some(1_794_528_000)
    );
    assert_eq!(release_published_at_from_payload(payload, "v0.102.0"), None);
    assert_eq!(
        release_published_at_from_payload(r#"{"tag_name":"v1","published_at":null}"#, "v1"),
        None
    );
    assert_eq!(release_published_at_from_payload("not json", "v1"), None);
}

#[test]
fn rfc3339_publish_time_parses_utc_and_offset_timestamps() {
    assert_eq!(
        parse_rfc3339_unix("2026-11-13T00:00:00Z"),
        Some(1_794_528_000)
    );
    assert_eq!(
        parse_rfc3339_unix("2026-11-13T08:00:00+08:00"),
        Some(1_794_528_000)
    );
    assert_eq!(parse_rfc3339_unix("   "), None);
    assert_eq!(parse_rfc3339_unix("not-a-date"), None);
}

#[tokio::test]
async fn lightweight_update_check_expires_stale_detail_and_304_rebuilds_new_version() {
    let state = test_state();
    {
        let db = state.db().unwrap();
        let mut old = detail("acme/tool", "acme", "tool");
        old.core.latest_version = "v0.2.1".to_string();
        old.releases = vec![asset(
            "app-0.2.1-setup.exe",
            "https://github.com/acme/tool/releases/download/v0.2.1/app-0.2.1-setup.exe",
        )];
        db.save_app_detail("acme/tool", &old).unwrap();
        let rel_ep = crate::github::github_latest_release_endpoint("acme", "tool");
        db.save_etag(
            &rel_ep,
            "\"r1\"",
            &release_json("v0.2.1", "app-0.2.1-setup.exe"),
            1,
        )
        .unwrap();
        let repo_ep = crate::github::github_repo_endpoint("acme", "tool");
        db.save_etag(
            &repo_ep,
            "\"repo-1\"",
            r#"{"name":"tool","stargazers_count":7,"forks_count":3,"default_branch":"main"}"#,
            1,
        )
        .unwrap();
        let readme_ep = crate::github::github_readme_endpoint("acme", "tool");
        db.save_etag(&readme_ep, "\"rd-1\"", "# Tool", 1).unwrap();
    }

    let step = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let step_srv = std::sync::Arc::clone(&step);
    let srv = serve(
        move |_req| match step_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
            0 => Reply::ok(release_json("v0.2.3", "app-0.2.3-setup.exe")).header("etag", "\"r2\""),
            _ => Reply::status("304 Not Modified"),
        },
    )
    .await;

    // 1. 轻量检查更新拉到 v0.2.3，必须使 app_details 中的 v0.2.1 立即过期（cached_at = 0）。
    let rel = resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(rel.tag, "v0.2.3");
    {
        let db = state.db().unwrap();
        let ttl = detail_ttl_secs(&db).max(60);
        assert!(
            db.get_app_detail("acme/tool", Some(ttl)).unwrap().is_none(),
            "lightweight update check must expire stale v0.2.1 app_details"
        );
        assert!(
            db.get_app_detail("acme/tool", None).unwrap().is_some(),
            "stale row must remain for offline fallback"
        );
    }

    // 2. 再次轻量检查返回 304 时，不得给旧 v0.2.1 详情续命。
    let rel2 = resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(rel2.tag, "v0.2.3");
    {
        let db = state.db().unwrap();
        let ttl = detail_ttl_secs(&db).max(60);
        assert!(
            db.get_app_detail("acme/tool", Some(ttl)).unwrap().is_none(),
            "304 on v0.2.3 must NOT touch mismatched v0.2.1 app_details"
        );
    }

    // 3. 打开详情或下载选包走 resolve_app_detail(..., false)：release 返回 304 时，
    //    reuse_304_cached 发现版本不一致并拒绝复用 v0.2.1，自动用 ETag 缓存里的 v0.2.3 载荷重建。
    let rebuilt = resolve_app_detail(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(rebuilt.core.latest_version, "v0.2.3");
    assert_eq!(rebuilt.releases.len(), 1);
    assert_eq!(rebuilt.releases[0].name, "app-0.2.3-setup.exe");

    let stored = state
        .db()
        .unwrap()
        .get_app_detail("acme/tool", None)
        .unwrap()
        .unwrap();
    assert_eq!(stored.core.latest_version, "v0.2.3");
    assert_eq!(stored.releases[0].name, "app-0.2.3-setup.exe");
}

#[tokio::test]
async fn same_tag_lightweight_advance_then_full_304_reprojects_every_asset_identity_field() {
    let state = test_state();
    let tag = "v1.0.0";
    let rel_ep = crate::github::github_latest_release_endpoint("acme", "tool");
    let mut old = detail("acme/tool", "acme", "tool");
    old.releases.clear();
    let mut assets = Vec::new();
    let mut expected = Vec::new();
    for (i, name) in [
        "studio.msixbundle",
        "portable.zip",
        "studio-arm64.zip",
        "studio-x64.msixbundle",
        "studio-macos.zip",
        "stable.zip",
    ]
    .into_iter()
    .enumerate()
    {
        let mut prev = asset(
            name,
            &format!("https://github.com/acme/tool/releases/download/{tag}/{name}"),
        );
        prev.upstream_id = Some((101 + i).to_string());
        prev.sha256 = Some("ab".repeat(32));
        let mut next = prev.clone();
        match i {
            0 => next.upstream_id = Some("804".into()),
            1 => next.download_url.push_str("?replacement"),
            2 => next.size_bytes += 83,
            3 => next.sha256 = Some("cd".repeat(32)),
            4 => next.sha256 = None,
            _ => {}
        }
        assets.push(
            serde_json::json!({"id": next.upstream_id.as_deref().unwrap().parse::<u64>().unwrap(),
            "name":name,"size":next.size_bytes,"browser_download_url":next.download_url,
            "digest":next.sha256.as_ref().map(|d|format!("sha256:{d}"))}),
        );
        old.releases.push(prev);
        expected.push(next);
    }
    let body = serde_json::json!({"tag_name":tag,"body":"same tag, new files","assets":assets})
        .to_string();
    state
        .db()
        .unwrap()
        .save_app_detail("acme/tool", &old)
        .unwrap();
    let srv = serve(move |req| {
        if req
            .lines()
            .next()
            .unwrap_or_default()
            .contains("/releases/latest")
        {
            if req
                .to_ascii_lowercase()
                .contains("if-none-match: \"changed\"")
            {
                Reply::status("304 Not Modified")
            } else {
                Reply::ok(body.clone()).header("etag", "\"changed\"")
            }
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;
    let light = resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(light.tag, tag);
    assert_eq!(
        state.db().unwrap().get_etag(&rel_ep).unwrap().as_deref(),
        Some("\"changed\"")
    );
    // Lightweight advanced only raw ETag; same-tag old full row is still present.
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_app_detail("acme/tool", None)
            .unwrap()
            .unwrap()
            .releases[0]
            .upstream_id,
        old.releases[0].upstream_id
    );
    let full = resolve_app_detail(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(full.releases.len(), expected.len());
    let stored = state
        .db()
        .unwrap()
        .get_app_detail("acme/tool", None)
        .unwrap()
        .unwrap();
    for next in expected {
        for row in [&full, &stored] {
            let actual = row.releases.iter().find(|a| a.name == next.name).unwrap();
            assert_eq!(
                (
                    &actual.upstream_id,
                    &actual.download_url,
                    actual.size_bytes,
                    &actual.sha256
                ),
                (
                    &next.upstream_id,
                    &next.download_url,
                    next.size_bytes,
                    &next.sha256
                ),
                "{}",
                next.name
            );
        }
    }
    let checks: Vec<_> = srv
        .requests()
        .into_iter()
        .filter(|r| r.lines().next().unwrap().contains("/releases/latest"))
        .collect();
    assert_eq!(checks.len(), 2);
    assert!(checks[1]
        .to_ascii_lowercase()
        .contains("if-none-match: \"changed\""));
}

#[tokio::test]
async fn unchanged_asset_with_replaced_manifest_requires_current_full_projection_etag() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    let state = test_state();
    let changed = Arc::new(AtomicBool::new(false));
    let phase = changed.clone();
    let srv=serve(move |req| {
        let request=req.lines().next().unwrap_or_default();
        let replacement=phase.load(Ordering::SeqCst);
        let etag=if replacement {"\"new\""} else {"\"original\""};
        if request.contains("/releases/latest") {
            if req.to_ascii_lowercase().contains(&format!("if-none-match: {etag}")) {
                return Reply::status("304 Not Modified");
            }
            let host=req.lines().find_map(|h|{let (k,v)=h.split_once(':')?;k.eq_ignore_ascii_case("host").then(||v.trim())}).unwrap();
            let data=serde_json::json!({"tag_name":"v1.0.0","body":"notes","assets":[
                {"name":"tool.zip","id":31,"size":2_000_000,"browser_download_url":"https://github.com/acme/tool/releases/download/v1.0.0/tool.zip"},
                {"name":"SHA256SUMS","id":if replacement {33}else{32},"size":80,"browser_download_url":format!("http://{host}/sums")}
            ]});
            Reply::ok(data.to_string()).header("etag",etag)
        } else if request.starts_with("GET /sums ") {
            Reply::ok(format!("{}  tool.zip\n", if replacement {"cd"}else{"ab"}.repeat(32)))
        } else if request.contains("/readme") { Reply::ok("# Tool") }
        else { Reply::ok(r#"{"name":"tool","default_branch":"main"}"#) }
    }).await;
    let first = resolve_app_detail(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(first.releases[0].sha256, Some("ab".repeat(32)));
    changed.store(true, Ordering::SeqCst);
    resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    let raw_ep = crate::github::github_latest_release_endpoint("acme", "tool");
    let marker = crate::github::detail_fetch::projection_etag_key(&raw_ep);
    assert_eq!(
        state.db().unwrap().get_etag(&raw_ep).unwrap().as_deref(),
        Some("\"new\"")
    );
    assert_eq!(
        state.db().unwrap().get_etag(&marker).unwrap().as_deref(),
        Some("\"original\"")
    );
    let full = resolve_app_detail(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(full.releases[0].sha256, Some("cd".repeat(32)));
    assert_eq!(
        state.db().unwrap().get_etag(&marker).unwrap().as_deref(),
        Some("\"new\"")
    );
    let same = resolve_app_detail_revalidated(&state, github(&srv.base), "acme/tool")
        .await
        .unwrap();
    assert_eq!(same.releases[0].sha256, full.releases[0].sha256);
    assert_eq!(
        srv.requests()
            .iter()
            .filter(|r| r.starts_with("GET /sums "))
            .count(),
        2
    );
    assert_eq!(
        srv.requests()
            .iter()
            .filter(|r| r.contains("/releases/latest")
                && r.to_ascii_lowercase().contains("if-none-match: \"new\""))
            .count(),
        2
    );
}

#[tokio::test]
async fn same_etag_rechecks_newly_eligible_sidecar_without_repeating_stable_plan() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
    const ID: &str = "acme/studio";
    const GUEST: &str = "studio-win-x86.msi";
    const NATIVE: &str = "studio-win-x64.msi";
    const PAYLOAD: &str = "legitimate isolated x86 fixture";
    let digest = yezi_model::sha256_digest_hex(PAYLOAD.as_bytes());
    for manifest in [false, true] {
        let state = test_state();
        let native = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
        *state.asset_host.lock().unwrap() = native;
        let changed = Arc::new(AtomicBool::new(false));
        let phase = changed.clone();
        let sidecar = digest.clone();
        let srv=serve(move |req| {
            let path=req.lines().next().and_then(|r|r.split_ascii_whitespace().nth(1)).unwrap();
            match path {
                "/repos/acme/studio/releases/latest" => {
                    if req.to_ascii_lowercase().contains("if-none-match: \"same-release\"") {return Reply::status("304 Not Modified");}
                    let host=req.lines().find_map(|h|{let (k,v)=h.split_once(':')?;k.eq_ignore_ascii_case("host").then(||v.trim())}).unwrap();
                    let mut assets=vec![
                        serde_json::json!({"name":GUEST,"size":2_000_000,"id":41,"browser_download_url":format!("http://{host}/guest.msi")}),
                        serde_json::json!({"name":NATIVE,"size":2_000_000,"id":42,"browser_download_url":format!("http://{host}/native.msi")}),
                        serde_json::json!({"name":format!("{GUEST}.sha256"),"size":65,"id":43,"browser_download_url":format!("http://{host}/guest.sha256")}),
                    ];
                    if manifest {
                        assets.push(serde_json::json!({"name":"SHA256SUMS","size":90,"id":44,"browser_download_url":format!("http://{host}/sums")}));
                    }
                    Reply::ok(serde_json::json!({"tag_name":"v1","body":"same bytes","assets":assets}).to_string()).header("etag","\"same-release\"")
                }
                "/sums" if !phase.load(Ordering::SeqCst) => Reply::ok(format!("{}  {NATIVE}\n","ab".repeat(32))),
                "/sums" => Reply::status("503 Service Unavailable"),
                "/guest.sha256" => Reply::ok(format!("{sidecar}\n")),
                "/guest.msi" => Reply::ok(PAYLOAD),
                "/repos/acme/studio/readme" => Reply::ok("# Studio"),
                _ => Reply::ok(r#"{"name":"studio","default_branch":"main"}"#),
            }
        }).await;
        let first = resolve_app_detail(&state, github(&srv.base), ID, false)
            .await
            .unwrap();
        let sha = |detail: &AppDetail, name: &str| {
            detail
                .releases
                .iter()
                .find(|a| a.name == name)
                .unwrap()
                .sha256
                .clone()
        };
        let count = |target: &str| {
            srv.requests()
                .iter()
                .filter(|req| {
                    req.lines()
                        .next()
                        .and_then(|r| r.split_ascii_whitespace().nth(1))
                        == Some(target)
                })
                .count()
        };
        assert_eq!(sha(&first, GUEST), None);
        assert_eq!(sha(&first, NATIVE), manifest.then(|| "ab".repeat(32)));
        assert_eq!(
            count("/guest.sha256"),
            0,
            "unsupported guests must not expand initial network work"
        );
        assert_eq!(count("/repos/acme/studio/releases/latest"), 1);
        assert!(sha(
            &resolve_app_detail_revalidated(&state, github(&srv.base), ID)
                .await
                .unwrap(),
            GUEST
        )
        .is_none());
        assert_eq!(count("/guest.sha256"), 0);
        changed.store(true, Ordering::SeqCst);
        *state.asset_host.lock().unwrap() = native.with_confirmed_guest(DetectedArch::X86);
        // The ordinary (non-forced) detail path used for exact file choice must
        // bypass its fresh TTL despite receiving the same validator.
        let picked = resolve_app_detail(&state, github(&srv.base), ID, false)
            .await
            .unwrap();
        assert_eq!(count("/repos/acme/studio/releases/latest"), 3);
        assert_eq!(count("/guest.sha256"), 1);
        assert_eq!(sha(&picked, GUEST), Some(digest.clone()));
        assert_eq!(
            sha(&picked, NATIVE),
            sha(&first, NATIVE),
            "same publication retains existing evidence when the manifest is briefly unavailable"
        );
        let exact = picked.releases.iter().find(|a| a.name == GUEST).unwrap();
        let body = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(&exact.download_url)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(Some(yezi_model::sha256_digest_hex(&body)), exact.sha256);
        assert_eq!(count("/guest.msi"), 1);
        let current = resolve_app_detail(&state, github(&srv.base), ID, false)
            .await
            .unwrap();
        assert_eq!(sha(&current, GUEST), Some(digest.clone()));
        assert_eq!(
            count("/repos/acme/studio/releases/latest"),
            3,
            "TTL reuses same policy"
        );
        let current = resolve_app_detail_revalidated(&state, github(&srv.base), ID)
            .await
            .unwrap();
        assert_eq!(sha(&current, GUEST), Some(digest.clone()));
        assert_eq!(count("/repos/acme/studio/releases/latest"), 4);
        assert_eq!(
            count("/guest.sha256"),
            1,
            "same-policy 304 must not get the sidecar again"
        );
        assert_eq!(count("/sums"), if manifest { 2 } else { 0 });
        assert_eq!(count("/native.msi"), 0);
        assert_eq!(
            srv.requests()
                .iter()
                .filter(|r| r
                    .to_ascii_lowercase()
                    .contains("if-none-match: \"same-release\""))
                .count(),
            3
        );
    }
}

#[tokio::test]
async fn late_304_and_200_cannot_replace_current_manifest_across_sqlite_connections() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use std::time::Duration;
    const ID: &str = "acme/studio";
    const PRIMARY: &str = "studio-win-x64.msi";
    for late_304 in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let dbpath = temp.path().join("release-race.sqlite3");
        let a = crate::TestCatalogHost::test_with(
            Database::open(&dbpath).unwrap(),
            crate::github::CatalogService::new_empty(),
        );
        let b = crate::TestCatalogHost::test_with(
            Database::open(&dbpath).unwrap(),
            crate::github::CatalogService::new_empty(),
        );
        let entered = Arc::new(tokio::sync::Notify::new());
        let counter = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(tokio::sync::Notify::new());
        let handler_entered = entered.clone();
        let handler_release = release.clone();
        let handler_phase = counter.clone();
        let server=crate::test_support::serve_concurrent(move |req| {
            let delayed=handler_entered.clone();
            let resume=handler_release.clone();
            let phase=handler_phase.clone();
            async move {
            let path=req.lines().next().and_then(|r|r.split_ascii_whitespace().nth(1)).unwrap();
            match path {
                "/repos/acme/studio/releases/latest"=>{
                    let host=req.lines().find_map(|h|{let (k,v)=h.split_once(':')?;k.eq_ignore_ascii_case("host").then(||v.trim())}).unwrap();
                    let payload=|validator:&str,manifest:&str,sum_id:u64| Reply::ok(serde_json::json!({
                        "tag_name":"v1","body":"same tag","assets":[
                            {"name":PRIMARY,"size":2_000_000,"id":51,"browser_download_url":format!("http://{host}/studio.msi")},
                            {"name":"SHA256SUMS","size":100,"id":sum_id,"browser_download_url":format!("http://{host}/{manifest}")}
                        ]
                    }).to_string()).header("etag",validator);
                    match phase.fetch_add(1,Ordering::SeqCst) {
                        0=>payload("\"old\"","old-sums",52),
                        1=>{
                            assert!(req.to_ascii_lowercase().contains("if-none-match: \"old\""));
                            delayed.notify_one();
                            tokio::time::timeout(Duration::from_secs(12),resume.notified()).await.unwrap();
                            if late_304 {Reply::status("304 Not Modified")}
                            else {payload("\"interim\"","old-sums",53)}
                        }
                        2=>{
                            assert!(req.to_ascii_lowercase().contains("if-none-match: \"old\""));
                            payload("\"win\"","new-sums",54)
                        },
                        _=>{
                            assert!(req.to_ascii_lowercase().contains("if-none-match: \"win\""));
                            Reply::status("304 Not Modified")
                        }
                    }
                }
                "/old-sums"=>Reply::ok(format!("{}  {PRIMARY}\n","ab".repeat(32))),
                "/new-sums"=>Reply::ok(format!("{}  {PRIMARY}\n","cd".repeat(32))),
                "/repos/acme/studio/readme"=>Reply::ok("# Studio"),
                _=>Reply::ok(r#"{"name":"studio","default_branch":"main"}"#),
            }
            }
        }).await;
        let sha = |row: &AppDetail| {
            row.releases
                .iter()
                .find(|r| r.name == PRIMARY)
                .unwrap()
                .sha256
                .clone()
                .unwrap()
        };
        let got = resolve_app_detail(&a, github(&server.base), ID, false)
            .await
            .unwrap();
        assert_eq!(sha(&got), "ab".repeat(32));
        let lag = async {
            resolve_app_detail_revalidated(&a, github(&server.base), ID)
                .await
                .unwrap()
        };
        let win = async {
            tokio::time::timeout(Duration::from_secs(6), entered.notified())
                .await
                .unwrap();
            let fresh = resolve_app_detail_revalidated(&b, github(&server.base), ID)
                .await
                .unwrap();
            release.notify_one();
            fresh
        };
        let (late, winner) = tokio::join!(lag, win);
        assert_eq!(sha(&winner), "cd".repeat(32));
        assert_eq!(
            sha(&late),
            sha(&winner),
            "late {} must return the winner",
            if late_304 { 304 } else { 200 }
        );
        for state in [&a, &b] {
            let db = state.db().unwrap();
            let raw = crate::github::github_latest_release_endpoint("acme", "studio");
            let marker = crate::github::detail_fetch::projection_etag_key(&raw);
            assert_eq!(db.get_etag(&raw).unwrap().as_deref(), Some("\"win\""));
            let (validator, host) = db.get_etag_and_payload(&marker).unwrap().unwrap();
            assert_eq!(validator, "\"win\"");
            assert_eq!(
                host,
                crate::github::detail_fetch::checksum_host_stamp(state.asset_target_host())
            );
            assert_eq!(
                sha(&db.get_app_detail(ID, None).unwrap().unwrap()),
                sha(&winner)
            );
        }
        let reopened = resolve_app_detail_revalidated(&b, github(&server.base), ID)
            .await
            .unwrap();
        assert_eq!(sha(&reopened), sha(&winner));
        assert_eq!(counter.load(Ordering::SeqCst), 4);
    }
}

#[tokio::test]
async fn ttl_hit_bypasses_when_update_results_or_etag_is_newer() {
    let srv = serve(|_| Reply::status("304 Not Modified")).await;

    // 场景 A：存量脏库中 app_details 为新鲜 TTL 内的 v0.2.1，而 api_etag_cache 已是 v0.2.3。
    let state_etag = test_state();
    {
        let db = state_etag.db().unwrap();
        let mut old = detail("acme/tool", "acme", "tool");
        old.core.latest_version = "v0.2.1".to_string();
        old.releases = vec![asset(
            "app-0.2.1-setup.exe",
            "https://example.com/0.2.1.exe",
        )];
        db.save_app_detail("acme/tool", &old).unwrap();
        db.save_etag(
            &crate::github::github_latest_release_endpoint("acme", "tool"),
            "\"r2\"",
            &release_json("v0.2.3", "app-0.2.3-setup.exe"),
            crate::now_secs(),
        )
        .unwrap();
        db.save_etag(
            &crate::github::github_repo_endpoint("acme", "tool"),
            "\"repo\"",
            r#"{"name":"tool","stargazers_count":7,"forks_count":3,"default_branch":"main"}"#,
            crate::now_secs(),
        )
        .unwrap();
        db.save_etag(
            &crate::github::github_readme_endpoint("acme", "tool"),
            "\"rd\"",
            "# Tool",
            crate::now_secs(),
        )
        .unwrap();
    }
    let healed_from_etag = resolve_app_detail(&state_etag, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(healed_from_etag.core.latest_version, "v0.2.3");
    assert_eq!(healed_from_etag.releases[0].name, "app-0.2.3-setup.exe");

    // 场景 B：app_details 为新鲜 TTL 内的 v0.2.1，而 update_results 已知 v0.2.3（绕过 TTL 触发联网拉取）。
    let state_upd = test_state();
    {
        let db = state_upd.db().unwrap();
        let mut old = detail("acme/tool", "acme", "tool");
        old.core.latest_version = "v0.2.1".to_string();
        db.save_app_detail("acme/tool", &old).unwrap();
        db.save_update_check(&crate::db::UpdateCheckRow {
            item: yezi_model::models::UpdateItem {
                release_target: None,
                app_id: "acme/tool".to_string(),
                app_name: "tool".to_string(),
                current_version: "v0.2.0".to_string(),
                latest_version: "v0.2.3".to_string(),
                changelog: String::new(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            build_changed: None,
            published_at: None,
            has_update: true,
            checked_at: crate::now_secs(),
        })
        .unwrap();
    }
    let srv_fresh = serve(|req| {
        if req.contains("/releases/latest") {
            Reply::ok(release_json("v0.2.3", "app-0.2.3-setup.exe"))
        } else if req.contains("/readme") {
            Reply::ok("# Tool")
        } else {
            Reply::ok(
                r#"{"name":"tool","stargazers_count":7,"forks_count":3,"default_branch":"main"}"#,
            )
        }
    })
    .await;
    let healed_from_upd =
        resolve_app_detail(&state_upd, github(&srv_fresh.base), "acme/tool", false)
            .await
            .unwrap();
    assert_eq!(healed_from_upd.core.latest_version, "v0.2.3");
    assert_eq!(healed_from_upd.releases[0].name, "app-0.2.3-setup.exe");
    assert!(srv_fresh.hits() >= 1);
}

#[test]
fn persist_github_detail_does_not_reuse_old_releases_even_at_same_tag() {
    let state = test_state();
    {
        let db = state.db().unwrap();
        let mut old = detail("acme/tool", "acme", "tool");
        old.core.latest_version = "v0.2.1".to_string();
        old.releases = vec![asset(
            "app-0.2.1-setup.exe",
            "https://example.com/0.2.1.exe",
        )];
        db.save_app_detail("acme/tool", &old).unwrap();
    }

    // 新版本 v0.2.3 的 releases 为空时，禁止从旧版本 v0.2.1 借用资产。
    let mut new_empty = detail("acme/tool", "acme", "tool");
    new_empty.core.latest_version = "v0.2.3".to_string();
    new_empty.releases = Vec::new();
    let (persisted, _) = persist_github_detail(
        &state,
        "acme/tool",
        &mut new_empty,
        None,
        &[],
        GithubPersist {
            auth: &RequestCredential::github(&state).unwrap(),
            now: 2_000,
            version: state.catalog().projection_version(),
            watch: None,
            clear_validators: false,
            confirmed: None,
            icon_cache_probe: None,
        },
    )
    .unwrap();
    assert!(persisted);
    assert!(
        new_empty.releases.is_empty(),
        "must not borrow v0.2.1 assets into v0.2.3"
    );

    // The same tag with a genuinely empty Release is not proof of old assets.
    {
        let db = state.db().unwrap();
        let mut old = detail("acme/tool", "acme", "tool");
        old.core.latest_version = "v0.2.1".to_string();
        old.releases = vec![asset(
            "app-0.2.1-setup.exe",
            "https://example.com/0.2.1.exe",
        )];
        db.save_app_detail("acme/tool", &old).unwrap();
    }
    let mut same_empty = detail("acme/tool", "acme", "tool");
    same_empty.core.latest_version = "v0.2.1".to_string();
    same_empty.releases = Vec::new();
    let (persisted_same, _) = persist_github_detail(
        &state,
        "acme/tool",
        &mut same_empty,
        None,
        &[],
        GithubPersist {
            auth: &RequestCredential::github(&state).unwrap(),
            now: 3_000,
            version: state.catalog().projection_version(),
            watch: None,
            clear_validators: false,
            confirmed: None,
            icon_cache_probe: None,
        },
    )
    .unwrap();
    assert!(persisted_same);
    assert!(same_empty.releases.is_empty());
    assert!(state
        .db()
        .unwrap()
        .get_app_detail("acme/tool", None)
        .unwrap()
        .unwrap()
        .releases
        .is_empty());
}

#[tokio::test]
async fn lightweight_release_force_forge_expires_mismatched_app_detail() {
    let state = test_state();
    {
        let db = state.db().unwrap();
        let mut old = detail("codeberg:o/r", "o", "r");
        old.core.forge = Some("codeberg".to_string());
        old.core.forge_host = Some("codeberg.org".to_string());
        old.core.latest_version = "v0.21.0".to_string();
        db.save_app_detail("codeberg:o/r", &old).unwrap();
    }
    let mock = MockForge::ok(Vec::new());
    let rel = resolve_latest_release_lightweight(&state, forge(&mock), "codeberg:o/r", true)
        .await
        .unwrap();
    assert_eq!(rel.tag, "v0.22.0");

    let db = state.db().unwrap();
    let ttl = detail_ttl_secs(&db).max(60);
    assert!(
        db.get_app_detail("codeberg:o/r", Some(ttl))
            .unwrap()
            .is_none(),
        "forge lightweight check must expire mismatched app_details row"
    );
}

#[tokio::test]
async fn corrupt_304_payload_never_renews_stale_app_detail_ttl() {
    let state = test_state();
    {
        let db = state.db().unwrap();
        let mut old = detail("acme/tool", "acme", "tool");
        old.core.latest_version = "v0.2.1".to_string();
        db.save_app_detail("acme/tool", &old).unwrap();
        db.exec_write("UPDATE app_details SET cached_at = 1", [])
            .unwrap();
        let rel_ep = crate::github::github_latest_release_endpoint("acme", "tool");
        db.save_etag(&rel_ep, "\"r-bad\"", "{corrupt-json", 1)
            .unwrap();
    }
    let srv = serve(|_| Reply::status("304 Not Modified")).await;

    assert!(
        resolve_platforms_lite(&state, github(&srv.base), "acme/tool", true)
            .await
            .is_err(),
        "corrupt 304 payload must error in platforms_lite"
    );
    let light = resolve_latest_release_lightweight(&state, github(&srv.base), "acme/tool", true)
        .await
        .expect("lightweight update check falls back to stale_row on corrupt 304");
    assert_eq!(light.tag, "v0.2.1");
    assert!(!light.remote_confirmed);

    let stored = state
        .db()
        .unwrap()
        .get_app_detail("acme/tool", None)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.cached_at,
        Some(1),
        "unverified 304 with corrupt ETag payload must never renew app_details.cached_at"
    );
}

async fn scoped_readme<F: std::future::Future>(
    state: &crate::TestCatalogHost,
    future: F,
) -> F::Output {
    crate::request_scope::memo_scope(RequestCredential::github(state).unwrap().key(), future).await
}

async fn resolve_readme_variants(
    state: &dyn CatalogHost,
    sources: DetailSources<'_>,
    id: &str,
    force_refresh: bool,
) -> crate::AppResult<Vec<crate::models::ReadmeVariant>> {
    resolve_readme(state, sources, id, force_refresh)
        .await
        .map(|fetched| fetched.variants)
}

#[tokio::test]
async fn resolve_readme_variants_respects_force_refresh_and_db_ttl_zero() {
    let state = test_state();
    let old_variants = vec![crate::models::ReadmeVariant {
        lang: "en-US".to_string(),
        path: "README.md".to_string(),
        markdown: "# Stale Variant".to_string(),
        read_at: None,
    }];
    {
        let db = state.db().unwrap();
        let mut old = detail("acme/rv", "acme", "rv");
        old.readme_variants = Some(old_variants.clone());
        db.save_app_detail("acme/rv", &old).unwrap();
    }
    scoped_readme(&state, async {
        state
            .catalog_ctx()
            .readme
            .store_readme_variants_memo("acme/rv", &old_variants, 3600);
    })
    .await;

    let srv = serve(|req| {
        if req.contains("/contents?ref=HEAD") {
            Reply::ok(r#"[{"name":"README.md","path":"README.md","type":"file"}]"#)
        } else if req.contains("/contents/README.md?ref=HEAD") {
            Reply::ok("# Fresh Variant")
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;

    // 1. 非强制且 TTL > 0：直接命中 DB 缓存，不触网。
    let cached = resolve_readme_variants(&state, github(&srv.base), "acme/rv", false)
        .await
        .unwrap();
    assert_eq!(cached[0].markdown, "# Stale Variant");
    assert_eq!(srv.hits(), 0);

    // 2. force_refresh = true：跳过 DB 与内存备忘直探远端，并写回新变体。
    let fresh = resolve_readme_variants(&state, github(&srv.base), "acme/rv", true)
        .await
        .unwrap();
    assert_eq!(fresh[0].markdown, "# Fresh Variant");
    assert!(srv.hits() > 0);
    let stored = state
        .db()
        .unwrap()
        .get_app_detail("acme/rv", None)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.readme_variants.as_ref().unwrap()[0].markdown,
        "# Fresh Variant"
    );

    // 3. 用户设置 detail_ttl_minutes = 0：非强制也跳过 DB 与内存备忘重验远端，且不回写内存备忘。
    state
        .db()
        .unwrap()
        .set_setting("detail_cache_ttl_minutes", "0")
        .unwrap();
    scoped_readme(&state, async {
        state
            .catalog_ctx()
            .readme
            .invalidate_readme_cache("acme", "rv", "acme/rv");
        state
            .catalog_ctx()
            .readme
            .store_readme_variants_memo("acme/rv", &old_variants, 3600);
    })
    .await;
    let hits_before = srv.hits();
    let revalidated = resolve_readme_variants(&state, github(&srv.base), "acme/rv", false)
        .await
        .unwrap();
    assert_eq!(revalidated[0].markdown, "# Fresh Variant");
    assert!(srv.hits() > hits_before);
    assert_eq!(
        scoped_readme(&state, async {
            state
                .catalog_ctx()
                .readme
                .cached_readme_variants_since("acme/rv", 3600, None)
        })
        .await
        .unwrap()[0]
            .markdown,
        "# Stale Variant",
        "detail_ttl_minutes=0 must not overwrite memo"
    );
}

#[tokio::test]
async fn resolve_readme_variants_discards_writeback_when_invalidated_inflight() {
    let state = test_state();
    {
        let db = state.db().unwrap();
        let mut row = detail("acme/race", "acme", "race");
        row.readme_variants = None;
        db.save_app_detail("acme/race", &row).unwrap();
    }
    state
        .catalog_ctx()
        .readme
        .invalidate_readme_cache("acme", "race", "acme/race");

    let key = RequestCredential::github(&state).unwrap().key();
    let memo = state.catalog_ctx().clone();
    let srv = crate::test_support::serve_concurrent(move |req| {
        let key = key.clone();
        let memo = memo.clone();
        async move {
            if req.contains("/contents?ref=HEAD") {
                // The simultaneous force refresh invalidates this same instance.
                crate::request_scope::memo_scope(key, async {
                    memo.readme
                        .invalidate_readme_cache("acme", "race", "acme/race");
                })
                .await;
                Reply::ok(r#"[{"name":"README.md","path":"README.md","type":"file"}]"#)
            } else if req.contains("/contents/README.md?ref=HEAD") {
                Reply::ok("# Pre-Refresh Stale")
            } else {
                Reply::status("404 Not Found")
            }
        }
    })
    .await;

    let res = resolve_readme_variants(&state, github(&srv.base), "acme/race", false)
        .await
        .unwrap();
    assert_eq!(res[0].markdown, "# Pre-Refresh Stale");
    // 在途期间发生失效：绝不回写到 memo 或 DB，避免污染后续请求。
    assert!(scoped_readme(&state, async {
        state
            .catalog_ctx()
            .readme
            .cached_readme_variants_since("acme/race", 3600, None)
    })
    .await
    .is_none());
    let db_row = state
        .db()
        .unwrap()
        .get_app_detail("acme/race", None)
        .unwrap()
        .unwrap();
    assert!(db_row.readme_variants.is_none());

    // 模拟在途期间发生 OAuth 吊销（clear_readme_memo_caches）：同样禁止写回 DB 或内存备忘。
    let memo = state.catalog_ctx().clone();
    let srv_oauth = serve(move |req| {
        if req.contains("/contents?ref=HEAD") {
            memo.readme.clear_readme_memo_caches();
            Reply::ok(r#"[{"name":"README.md","path":"README.md","type":"file"}]"#)
        } else if req.contains("/contents/README.md?ref=HEAD") {
            Reply::ok("# Pre-Logout Secret")
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;

    let res_oauth = resolve_readme_variants(&state, github(&srv_oauth.base), "acme/race", false)
        .await
        .unwrap();
    assert_eq!(res_oauth[0].markdown, "# Pre-Logout Secret");
    assert!(scoped_readme(&state, async {
        state
            .catalog_ctx()
            .readme
            .cached_readme_variants_since("acme/race", 3600, None)
    })
    .await
    .is_none());
    let db_row_after = state
        .db()
        .unwrap()
        .get_app_detail("acme/race", None)
        .unwrap()
        .unwrap();
    assert!(db_row_after.readme_variants.is_none());
}

/// 一个中英双语仓库：README 的 ETag 与目录列表的 `sha` 都是文件内容的标识，与 GitHub 一致。
async fn serve_bilingual_repo(
    english: Arc<Mutex<&'static str>>,
) -> crate::test_support::TestServer {
    serve(move |req| {
        let english = *english.lock().unwrap();
        let sha = |text: &str| format!("{:040x}", text.len());
        if req.contains("/releases/latest") {
            return Reply::ok(release_json("v1.0.0", "app-setup.exe")).header("ETag", "\"rel\"");
        }
        match request_path(req) {
            "/repos/acme/tool" => Reply::ok(r#"{"stargazers_count":9,"forks_count":1}"#),
            "/repos/acme/tool/readme" | "/repos/acme/tool/contents/README.md?ref=HEAD" => {
                Reply::ok(english).header("ETag", format!("\"{}\"", sha(english)))
            }
            "/repos/acme/tool/contents?ref=HEAD" => Reply::ok(
                serde_json::json!([
                    {"name": "README.md", "path": "README.md", "type": "file", "sha": sha(english)},
                    {"name": "README.zh-CN.md", "path": "README.zh-CN.md", "type": "file", "sha": sha("# 中文")},
                ])
                .to_string(),
            ),
            "/repos/acme/tool/contents/README.zh-CN.md?ref=HEAD" => Reply::ok("# 中文"),
            _ => Reply::status("404 Not Found"),
        }
    })
    .await
}

fn request_path(req: &str) -> &str {
    req.split_whitespace().nth(1).unwrap_or_default()
}

/// `skip` 之后收到的请求路径（排序后）。
fn sent_since(srv: &crate::test_support::TestServer, skip: usize) -> Vec<String> {
    let mut paths: Vec<String> = srv.requests()[skip..]
        .iter()
        .map(|req| {
            request_path(req)
                .trim_start_matches("/repos/acme/tool")
                .to_owned()
        })
        .collect();
    paths.sort();
    paths
}

fn texts(variants: &[crate::models::ReadmeVariant]) -> Vec<&str> {
    variants.iter().map(|v| v.markdown.as_str()).collect()
}

/// 两个客户端打开详情时同时请求详情和 README 变体，先后不定。
#[tokio::test]
async fn opening_an_app_requests_every_part_once() {
    for readme_first in [true, false] {
        let state = test_state();
        let mut official = catalog_item("acme/tool", &["windows"]);
        official.icon = "https://example.test/tool.png".into();
        state.catalog().update_items(vec![official]);
        let srv = serve_bilingual_repo(Arc::new(Mutex::new("# English"))).await;
        let detail = resolve_app_detail(&state, github(&srv.base), "acme/tool", false);
        let readme = resolve_readme_variants(&state, github(&srv.base), "acme/tool", false);
        let (detail, variants) = if readme_first {
            let (readme, detail) = tokio::join!(biased; readme, detail);
            (detail.unwrap(), readme.unwrap())
        } else {
            let (detail, readme) = tokio::join!(biased; detail, readme);
            (detail.unwrap(), readme.unwrap())
        };

        assert_eq!(detail.core.icon, "https://example.test/tool.png");
        assert_eq!(detail.readme_markdown, "# English");
        assert_eq!(texts(&variants), ["# 中文", "# English"]);
        assert_eq!(
            sent_since(&srv, 0),
            [
                "",
                "/contents/README.zh-CN.md?ref=HEAD",
                "/contents?ref=HEAD",
                "/readme",
                "/releases/latest",
            ]
        );
    }
}

#[tokio::test]
async fn default_readme_is_downloaded_again_only_when_its_content_changed() {
    let state = test_state();
    let english = Arc::new(Mutex::new("# English"));
    let srv = serve_bilingual_repo(english.clone()).await;
    resolve_app_detail(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();

    // 内容没变：只列目录并取详情没有的中文版。
    let before = srv.hits();
    let same = resolve_readme_variants(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(texts(&same), ["# 中文", "# English"]);
    assert_eq!(
        sent_since(&srv, before),
        ["/contents/README.zh-CN.md?ref=HEAD", "/contents?ref=HEAD"]
    );

    // 详情之后上游改了 README：不能拿旧原文充数。
    *english.lock().unwrap() = "# English, revised";
    let before = srv.hits();
    let revised = resolve_readme_variants(&state, github(&srv.base), "acme/tool", true)
        .await
        .unwrap();
    assert_eq!(texts(&revised), ["# 中文", "# English, revised"]);
    assert!(sent_since(&srv, before).contains(&"/contents/README.md?ref=HEAD".to_owned()));
}

/// 收录库已给出图标时，探测结果不会被采用，所以不探测；README 里的 Logo 仍作备选。
#[tokio::test]
async fn official_icon_skips_the_repository_icon_lookup() {
    let state = test_state();
    let mut official = catalog_item("acme/tool", &["windows"]);
    official.icon = "https://example.test/tool.png".into();
    state.catalog().update_items(vec![official]);
    let srv = serve_bilingual_repo(Arc::new(Mutex::new("![logo](assets/logo.png)"))).await;
    let out = state
        .catalog()
        .fetch_app_detail(
            "acme/tool",
            Default::default(),
            None,
            Some("synthetic-only"),
            Some(&srv.base),
            state.asset_target_host(),
        )
        .await
        .unwrap();
    assert!(
        out.diag.steps.contains(&"icon:official".to_owned()),
        "{:?}",
        out.diag.steps
    );
    let icon = out.icon_resolution.unwrap();
    assert_eq!(
        (icon.icon.as_str(), icon.level),
        ("https://example.test/tool.png", Some(1))
    );
    assert!(icon
        .extra_l4_url
        .is_some_and(|url| url.ends_with("assets/logo.png")));
}

#[tokio::test]
async fn resolve_github_detail_backfills_concurrent_readme_variants_and_rejects_old_version() {
    // 1. 同版本并发：get_readme_variants 先写入内存备忘后，resolve_github_detail 落盘应保留变体而非覆写为 NULL。
    let state_same = test_state();
    {
        let db = state_same.db().unwrap();
        let mut old = detail("acme/same", "acme", "same");
        old.core.latest_version = "v1.0.0".to_string();
        old.readme_variants = None;
        db.save_app_detail("acme/same", &old).unwrap();
        db.exec_write("UPDATE app_details SET cached_at = 1", [])
            .unwrap();
    }
    state_same
        .catalog_ctx()
        .readme
        .invalidate_readme_cache("acme", "same", "acme/same");
    let concurrent_variants = vec![crate::models::ReadmeVariant {
        lang: "zh-CN".to_string(),
        path: "README.zh-CN.md".to_string(),
        markdown: "# 并发变体".to_string(),
        read_at: None,
    }];
    let key = RequestCredential::github(&state_same).unwrap().key();
    let memo = state_same.catalog_ctx().clone();
    let srv_same = crate::test_support::serve_concurrent(move |req| {
        let key = key.clone();
        let memo = memo.clone();
        let variants = concurrent_variants.clone();
        async move {
            if req.contains("GET /repos/acme/same ") {
                // The same instance's README read completed during the detail request.
                crate::request_scope::memo_scope(key, async {
                    memo.readme
                        .store_readme_variants_memo("acme/same", &variants, 3600);
                })
                .await;
                Reply::ok(r#"{"stargazers_count":9,"forks_count":1,"description":"Same"}"#)
            } else if req.contains("/releases/latest") {
                Reply::ok(r#"{"tag_name":"v1.0.0","body":"notes","assets":[]}"#)
            } else if req.contains("/readme") {
                Reply::ok("# Base")
            } else {
                Reply::status("404 Not Found")
            }
        }
    })
    .await;

    let fetched = resolve_app_detail(&state_same, github(&srv_same.base), "acme/same", false)
        .await
        .unwrap();
    assert!(srv_same.hits() > 0);
    assert_eq!(
        fetched.readme_variants.as_ref().unwrap()[0].markdown,
        "# 并发变体"
    );
    let db_same = state_same
        .db()
        .unwrap()
        .get_app_detail("acme/same", None)
        .unwrap()
        .unwrap();
    assert_eq!(
        db_same.readme_variants.as_ref().unwrap()[0].markdown,
        "# 并发变体"
    );

    // 2. 版本切换：早于本次详情请求开始的旧版本备忘不得被回填到新版本详情中。
    let state_bump = test_state();
    {
        let db = state_bump.db().unwrap();
        let mut old = detail("acme/bump", "acme", "bump");
        old.core.latest_version = "v1.0.0".to_string();
        old.readme_variants = None;
        db.save_app_detail("acme/bump", &old).unwrap();
        db.exec_write("UPDATE app_details SET cached_at = 1", [])
            .unwrap();
    }
    state_bump
        .catalog_ctx()
        .readme
        .invalidate_readme_cache("acme", "bump", "acme/bump");
    let stale_old_ver_variants = vec![crate::models::ReadmeVariant {
        lang: "en-US".to_string(),
        path: "README.md".to_string(),
        markdown: "# Old Version Variant".to_string(),
        read_at: None,
    }];
    let older_ts = crate::github::http::now_secs().saturating_sub(60);
    scoped_readme(&state_bump, async {
        state_bump
            .catalog_ctx()
            .readme
            .store_readme_variants_memo_at("acme/bump", &stale_old_ver_variants, 3600, older_ts);
    })
    .await;
    let srv_bump = serve(|req| {
        if req.contains("GET /repos/acme/bump ") {
            Reply::ok(r#"{"stargazers_count":10,"forks_count":2,"description":"Bumped"}"#)
        } else if req.contains("/releases/latest") {
            Reply::ok(r#"{"tag_name":"v2.0.0","body":"v2 notes","assets":[]}"#)
        } else if req.contains("/readme") {
            Reply::ok("# V2 Base")
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;

    let bumped = resolve_app_detail(&state_bump, github(&srv_bump.base), "acme/bump", false)
        .await
        .unwrap();
    assert_eq!(bumped.core.latest_version, "v2.0.0");
    assert!(
        bumped.readme_variants.is_none(),
        "pre-request memo from v1.0.0 must not be backfilled onto v2.0.0"
    );
}

#[test]
fn previously_fetched_detail_cannot_restore_catalog_overlay_after_source_change() {
    use crate::github::catalog_service::{CatalogSnapshot, CatalogVia};

    let state = test_state();
    let url = "https://example.test/catalog.json".to_string();
    let mut source_item = catalog_item("acme/tool", &["windows"]);
    source_item.name = "old owner".into();
    let update = CatalogSnapshot {
        url: url.clone(),
        items: vec![source_item],
        etag: None,
        via: CatalogVia::Direct,
    };
    let apply = |sources: &[String], updates: &[CatalogSnapshot]| {
        let db = state.db().unwrap();
        let projection = db
            .with_immediate_transaction(|| {
                state
                    .catalog()
                    .reconcile_sources(&db, None, sources, updates)?;
                state.catalog().read_projection(&db)
            })
            .unwrap();
        state.catalog().publish_projection(projection);
    };
    apply(std::slice::from_ref(&url), std::slice::from_ref(&update));
    let generation = state.catalog().projection_version();
    let mut delayed = detail("acme/tool", "acme", "tool");
    delayed.core.name = "stale payload".into();
    delayed.core.icon = "https://raw.githubusercontent.com/acme/tool/old.png".into();
    apply(&[], &[]);
    // A → 无源 → A 也不能让旧请求越过写入护栏。
    apply(&[url], &[update]);
    assert!(persist_github_detail(
        &state,
        "acme/tool",
        &mut delayed,
        None,
        &[],
        GithubPersist {
            auth: &RequestCredential::github(&state).unwrap(),
            now: 1_000,
            version: generation,
            watch: None,
            clear_validators: false,
            confirmed: None,
            icon_cache_probe: None,
        }
    )
    .is_err());
    let db = state.db().unwrap();
    assert!(db.get_app_detail("acme/tool", None).unwrap().is_none());
    assert!(db.get_icon_cycle("acme/tool").unwrap().is_none());
    assert_eq!(
        state.catalog().get_catalog_item("acme/tool").unwrap().name,
        "old owner"
    );
}

#[test]
fn other_connection_cannot_restore_removed_catalog_metadata_from_delayed_detail() {
    use crate::github::catalog_service::{CatalogSnapshot, CatalogVia};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.db");
    let state = crate::TestCatalogHost::test_with(
        Database::open(&path).unwrap(),
        crate::github::CatalogService::new_empty(),
    );
    let other = Database::open(&path).unwrap();
    let url = "https://example.test/catalog.json".to_string();
    let update = CatalogSnapshot {
        url: url.clone(),
        items: vec![catalog_item("acme/tool", &["windows"])],
        etag: None,
        via: CatalogVia::Direct,
    };
    let apply = |db: &Database, urls: &[String], updates: &[CatalogSnapshot]| {
        db.with_immediate_transaction(|| {
            state.catalog().reconcile_sources(db, None, urls, updates)?;
            Ok(())
        })
    };
    apply(
        &other,
        std::slice::from_ref(&url),
        std::slice::from_ref(&update),
    )
    .unwrap();
    state.catalog().sync_from_db(&state.db().unwrap()).unwrap();
    let version = state.catalog().projection_version();
    let mut refresh = update.clone();
    refresh.items[0].name = "same source".into();
    apply(&other, std::slice::from_ref(&url), &[refresh]).unwrap();
    assert_eq!(
        other.catalog_projection_revision().unwrap(),
        version.revision
    );
    let failed: rusqlite::Result<()> = other.with_immediate_transaction(|| {
        state.catalog().reconcile_sources(&other, None, &[], &[])?;
        Err(rusqlite::Error::InvalidQuery)
    });
    assert!(failed.is_err());
    assert_eq!(
        other.catalog_projection_revision().unwrap(),
        version.revision
    );
    apply(&other, &[], &[]).unwrap();
    assert_ne!(
        other.catalog_projection_revision().unwrap(),
        version.revision
    );
    assert!(state.catalog().is_cataloged("acme/tool"));
    let mut delayed = detail("acme/tool", "acme", "tool");
    delayed.core.icon = "https://raw.githubusercontent.com/acme/tool/old.png".into();
    assert_eq!(
        persist_github_detail(
            &state,
            "acme/tool",
            &mut delayed,
            None,
            &[],
            GithubPersist {
                auth: &RequestCredential::github(&state).unwrap(),
                now: 1000,
                version,
                watch: None,
                clear_validators: false,
                confirmed: None,
                icon_cache_probe: None,
            }
        )
        .unwrap_err(),
        CATALOG_CHANGED,
    );
    assert!(other.get_app_detail("acme/tool", None).unwrap().is_none());
    assert!(other.get_icon_cycle("acme/tool").unwrap().is_none());
    assert!(!state.catalog().is_cataloged("acme/tool"));
}

#[test]
fn staged_icon_cache_probe_cannot_overwrite_a_newer_selection() {
    let mut cycle = crate::db::AppIconCycle::new("o/r", "o", "r");
    cycle.selected_url = "https://example.com/current.png".into();
    let old = DetailIconCacheProbe {
        url: "https://example.com/old.png".into(),
        filename: "old.png".into(),
    };
    adopt_detail_icon_probe(&mut cycle, Some(&old));
    assert!(cycle.cache_file.is_empty());
    let current = DetailIconCacheProbe {
        url: cycle.selected_url.clone(),
        filename: "current.png".into(),
    };
    adopt_detail_icon_probe(&mut cycle, Some(&current));
    assert_eq!(cycle.cache_file, "current.png");
    cycle.cache_file = "newer.png".into();
    adopt_detail_icon_probe(&mut cycle, Some(&current));
    assert_eq!(cycle.cache_file, "newer.png");
}

#[tokio::test]
async fn cached_projection_only_plans_platforms_atomic_async_backfill_rolls_back_and_retries() {
    let state = test_state();
    let id = "acme/ttl-plan";
    let mut item = catalog_item(id, &[]);
    item.is_verified = false;
    item.homepage = Some("https://example.com/ttl-plan".into());
    {
        let db = state.db().unwrap();
        // In this legacy overlap fixture the remote row is genuinely trusted,
        // so both the remote and unarchived local row remain visible.
        let official = crate::config::get_project_config()
            .catalog
            .default_source_url
            .as_str();
        db.with_immediate_transaction(|| {
            db.save_catalog_snapshot_in_tx(
                official,
                &crate::db::catalog::StoredCatalogSnapshot {
                    items: vec![item.clone()],
                    etag: None,
                    trusted: true,
                },
            )?;
            db.upsert_catalog_item_in_tx(&item, official)
        })
        .unwrap();
        db.upsert_custom_app_payload(&item).unwrap();
        db.mark_custom_app_collected(id).unwrap();
        state.catalog().sync_from_db(&db).unwrap();
        db.save_app_detail(id, &current_detail(id, "acme", "ttl-plan"))
            .unwrap();
    }
    let project = project_from_cache(&state, id, true).unwrap();
    assert_eq!(project.detail.core.platforms, ["windows"]);
    assert!(project.platform_backfill.is_some());
    let check = |revision, platforms: &[String]| {
        let db = state.db().unwrap();
        assert_eq!(
            db.get_catalog_app(id).unwrap().unwrap().platforms,
            platforms
        );
        assert_eq!(
            db.get_custom_app(id).unwrap().unwrap().item.platforms,
            platforms
        );
        assert_eq!(
            state.catalog().get_catalog_item(id).unwrap().platforms,
            platforms
        );
        assert_eq!(db.catalog_projection_revision().unwrap(), revision);
        assert_eq!(state.catalog().projection_version().revision, revision);
    };
    let rev = state.catalog().projection_version().revision;
    check(rev, &[]);
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch(
            "CREATE TRIGGER fail_custom_backfill BEFORE UPDATE OF payload_json ON custom_apps
         BEGIN SELECT RAISE(ABORT, 'injected backfill failure'); END;",
        )
        .unwrap();
    let hit = resolve_app_detail(&state, DetailSources::default(), id, false)
        .await
        .unwrap();
    assert_eq!(hit.core.platforms, ["windows"]);
    check(rev, &[]);
    state
        .db()
        .unwrap()
        .conn()
        .execute_batch("DROP TRIGGER fail_custom_backfill;")
        .unwrap();
    let hit = resolve_app_detail(&state, DetailSources::default(), id, false)
        .await
        .unwrap();
    assert_eq!(hit.core.platforms, ["windows"]);
    check(rev + 1, &["windows".to_string()]);
}

#[test]
fn old_cache_hint_cannot_apply_after_same_tag_replaces_platform_inputs_or_library_changes() {
    let state = test_state();
    let id = "acme/late-platform";
    {
        let db = state.db().unwrap();
        db.seed_catalog_apps_if_empty(&[catalog_item(id, &[])])
            .unwrap();
        state.catalog().sync_from_db(&db).unwrap();
        db.save_app_detail(id, &current_detail(id, "acme", "late-platform"))
            .unwrap();
    }
    let hint = project_from_cache(&state, id, true)
        .unwrap()
        .platform_backfill
        .unwrap();
    let db = state.db().unwrap();
    db.exec_write(
        "UPDATE app_details SET releases_json='[]' WHERE app_id=?1",
        [id],
    )
    .unwrap();
    assert!(commit_cached_platform_backfill(&db, hint)
        .unwrap()
        .is_none());
    assert!(db
        .get_catalog_app(id)
        .unwrap()
        .unwrap()
        .platforms
        .is_empty());
    db.save_app_detail(id, &current_detail(id, "acme", "late-platform"))
        .unwrap();
    drop(db);
    let hint = project_from_cache(&state, id, true)
        .unwrap()
        .platform_backfill
        .unwrap();
    let db = state.db().unwrap();
    state
        .catalog()
        .save_custom_draft(&db, catalog_item("acme/other", &[]))
        .unwrap();
    assert!(commit_cached_platform_backfill(&db, hint)
        .unwrap()
        .is_none());
    assert!(db
        .get_catalog_app(id)
        .unwrap()
        .unwrap()
        .platforms
        .is_empty());
}

#[test]
fn local_release_snapshot_expires_only_conflicting_details_and_keeps_offline_assets() {
    let db = Database::open_in_memory().unwrap();
    let id = "acme/tool";
    let mut item = catalog_item(id, &["windows"]);
    item.homepage = Some("https://example.com".into());
    item.owner = "Acme".into();
    item.repo = "Tool".into();
    db.upsert_custom_app_payload(&item).unwrap();
    db.mark_custom_app_collected(id).unwrap();
    let save = |day: &str, at: i64, tag: Option<&str>| {
        let snapshot = crate::db::local_releases::LocalRelease {
            published_at: None,
            id: id.into(),
            stars: 4,
            forks: 2,
            tag: tag.map(str::to_owned),
            released_at: tag.map(|_| day.to_string()),
        };
        db.with_immediate_transaction(|| db.save_local_releases_in_tx(&[snapshot], day, at))
            .unwrap()
    };
    let old = detail(id, "Acme", "Tool");
    db.save_app_detail(id, &old).unwrap();
    let fresh = || db.get_app_detail(id, Some(3600)).unwrap().is_some();
    assert!(save("2026-11-11", 100, Some("v1.0.0")));
    assert!(fresh());
    assert!(save("2026-11-12", 101, Some("v2")));
    assert!(!fresh());
    let catalog = CatalogService::new_empty();
    catalog.sync_from_db(&db).unwrap();
    let stale = DetailRepository::project_detail(&db, &catalog, id, None, true).unwrap();
    assert_eq!(stale.core.released_at, None);
    assert_eq!(
        db.get_app_detail(id, None).unwrap().unwrap().releases,
        old.releases
    );
    db.save_app_detail(id, &old).unwrap();
    let url = crate::github::github_latest_release_endpoint("acme", "tool");
    db.save_etag(&url, "v1", &release_json("v1.0.0", "tool.exe"), 104)
        .unwrap();
    assert!(save("2026-11-13", 102, Some("v3")));
    assert!(fresh());
    assert_eq!(
        db.list_local_library_items().unwrap()[0].default_version,
        "v1.0.0"
    );
    assert!(save("2026-11-14", 105, None));
    assert!(!fresh());
    assert!(db.list_local_library_items().unwrap()[0]
        .released_at
        .is_none());
}

#[tokio::test]
async fn confirmed_rest_release_updates_local_feed_and_notifies_only_on_change() {
    for mode in ["detail", "detail_no_etag", "lightweight", "platforms"] {
        let mut state = test_state();
        let hub = std::sync::Arc::new(crate::events::EventHub::default());
        state.signals = crate::RuntimeSignals::with_hub(hub.clone());
        let mut events = hub.subscribe();
        let id = "acme/tool";
        {
            let db = state.db().unwrap();
            let mut item = catalog_item(id, &[]);
            item.homepage = Some("https://example.org".into());
            db.upsert_custom_app_payload(&item).unwrap();
            db.mark_custom_app_collected(id).unwrap();
            state.catalog.sync_from_db(&db).unwrap();
        }
        let srv = serve(move |req| {
            if req.contains("/releases/latest") {
                if req.to_ascii_lowercase().contains("if-none-match") {
                    return Reply::status("304 Not Modified");
                }
                let reply = Reply::ok(release_json("v10", "tool-setup.exe"));
                if matches!(mode, "platforms" | "detail_no_etag") {
                    return reply;
                }
                return reply.header("etag", "r10");
            }
            Reply::status("404 Not Found")
        })
        .await;
        let source = github(&srv.base);
        match mode {
            "detail" | "detail_no_etag" => {
                let d = resolve_app_detail(&state, source, id, false).await.unwrap();
                assert_eq!(d.core.released_at.as_deref(), Some("2026-11-13"));
                let url = crate::github::github_latest_release_endpoint("acme", "tool");
                let expected_etag = if mode == "detail" { "r10" } else { "" };
                assert_eq!(
                    state.db().unwrap().get_etag_and_payload(&url).unwrap(),
                    Some((expected_etag.into(), release_json("v10", "tool-setup.exe")))
                );
            }
            "platforms" => {
                resolve_platforms_lite(&state, source, id, true)
                    .await
                    .unwrap();
            }
            _ => {
                resolve_latest_release_lightweight(&state, source, id, true)
                    .await
                    .unwrap();
            }
        }
        let item = state.catalog.get_catalog_item(id).unwrap();
        assert_eq!(item.default_version, "v10", "{mode}");
        assert_eq!(item.released_at.as_deref(), Some("2026-11-13"), "{mode}");
        assert!(
            matches!(
                events.try_recv(),
                Ok(crate::events::CoreEvent::CatalogSynced)
            ),
            "{mode}"
        );
        resolve_latest_release_lightweight(&state, source, id, true)
            .await
            .unwrap();
        assert!(events.try_recv().is_err(), "{mode}");
        let db = state.db().unwrap();
        state.catalog.sync_from_db(&db).unwrap();
        assert_eq!(
            state.catalog.get_catalog_item(id).unwrap().released_at,
            item.released_at
        );
    }
}

#[tokio::test]
async fn review_probe_readme_after_detail_does_not_restart_it_with_zero_ttl() {
    let state = test_state();
    let mut official = catalog_item("acme/tool", &["windows"]);
    official.icon = "https://example.test/tool.png".into();
    state.catalog().update_items(vec![official]);
    state
        .db()
        .unwrap()
        .set_setting("detail_cache_ttl_minutes", "0")
        .unwrap();
    let srv = serve_bilingual_repo(Arc::new(Mutex::new("# English"))).await;
    resolve_app_detail(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    let n = srv.hits();
    resolve_readme_variants(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    let extra = sent_since(&srv, n);
    assert_eq!(
        extra,
        ["/contents/README.zh-CN.md?ref=HEAD", "/contents?ref=HEAD"]
    );
}

#[tokio::test]
async fn variants_without_a_detail_request_only_load_the_directory_and_files() {
    let state = test_state();
    let srv = serve_bilingual_repo(Arc::new(Mutex::new("# English"))).await;
    let variants = resolve_readme_variants(&state, github(&srv.base), "acme/tool", false)
        .await
        .unwrap();
    assert_eq!(texts(&variants), ["# 中文", "# English"]);
    assert_eq!(
        sent_since(&srv, 0),
        [
            "/contents/README.md?ref=HEAD",
            "/contents/README.zh-CN.md?ref=HEAD",
            "/contents?ref=HEAD"
        ]
    );
}

#[tokio::test]
async fn detail_respects_a_list_icon_miss_even_on_refresh() {
    let state = test_state();
    let key = crate::icons::iconless_key("Acme", "Tool");
    let now = crate::now_secs();
    state.db().unwrap().save_etag(&key, "", "", now).unwrap();
    let srv = serve_bilingual_repo(Arc::new(Mutex::new("# English"))).await;
    let pre = prefetch_detail_etags(&state.db().unwrap(), "acme", "tool", "acme", "tool").unwrap();
    assert!(pre.iconless);
    let out = state
        .catalog()
        .fetch_app_detail(
            "acme/tool",
            pre,
            None,
            Some("synthetic-only"),
            Some(&srv.base),
            state.asset_target_host(),
        )
        .await
        .unwrap();
    assert!(out.diag.steps.contains(&"icon:cached_miss".to_owned()));
    assert!(!out.etag_writes.iter().any(|w| w.url == key));
}

#[tokio::test]
async fn revoked_readme_never_launches_file_requests() {
    let state = test_state();
    *state.github_token.lock().unwrap() = Some("synthetic".into());
    let signals = state.signals.clone();
    let srv = serve(move |_| {
        signals.replace_oauth_session(None);
        Reply::ok(r#"[{"name":"README.md","type":"file","path":"README.md","sha":"123"}]"#)
    })
    .await;
    assert!(
        resolve_readme_variants(&state, github(&srv.base), "acme/tool", false)
            .await
            .is_err()
    );
    assert_eq!(sent_since(&srv, 0), ["/contents?ref=HEAD"]);
}

#[tokio::test]
async fn same_tag_asset_removal_invalidates_detail_platforms() {
    let state = test_state();
    let id = "acme/tool";
    let mut old = detail(id, "acme", "tool");
    old.core.latest_version = "v1".into();
    state.db().unwrap().save_app_detail(id, &old).unwrap();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let srv=serve(|_| Reply::ok(r#"{"data":{"r0":{"isPrivate":false,"visibility":"PUBLIC","latestRelease":{"tagName":"v1","releaseAssets":{"nodes":[],"pageInfo":{"hasNextPage":false}}}}}}"#)).await;
    let sources = github(&srv.base);
    let batch = resolve_platforms_lite_batch(
        &state,
        sources,
        &[id.into()],
        true,
        RequestCredential::github(&state).unwrap(),
    )
    .await
    .unwrap();
    assert!(batch
        .resolve(&state, sources, id, true)
        .await
        .unwrap()
        .platforms
        .is_empty());
    assert!(resolve_platforms_lite(&state, sources, id, false)
        .await
        .unwrap()
        .platforms
        .is_empty());
    assert_eq!(srv.hits(), 1);
}

#[tokio::test]
async fn graphql_same_tag_rebuild_expires_only_changed_details_and_preserves_validators() {
    let state = test_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let id = "acme/tool";
    let endpoint = crate::github::github_latest_release_endpoint("acme", "tool");
    let srv=serve(|_|Reply::ok(serde_json::json!({"data":{"r0":{"latestRelease":{
        "tagName":"v1.0.0","description":"new","publishedAt":null,
        "releaseAssets":{"pageInfo":{"hasNextPage":false},"nodes":[{"name":"tool.deb","digest":format!("sha256:{}","a".repeat(64))}]}
    }}}}).to_string())).await;
    for (hash, fresh) in [("a", true), ("b", false)] {
        let mut cached = detail(id, "acme", "tool");
        cached.releases[0].name = "tool.deb".into();
        cached.releases[0].sha256 = Some(hash.repeat(64));
        {
            let db = state.db().unwrap();
            db.save_app_detail(id, &cached).unwrap();
            db.save_etag(&endpoint, "validator", "original", 12)
                .unwrap();
        }
        let mut batch = UpdateBatch::new(&state, true, UpdateKind::Installed).unwrap();
        let rows = batch
            .fetch(
                &state,
                Some(&srv.base),
                &[UpdateTarget {
                    id,
                    asset: Some("tool.deb"),
                }],
            )
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        let db = state.db().unwrap();
        assert_eq!(db.get_app_detail(id, Some(3600)).unwrap().is_some(), fresh);
        assert_eq!(
            db.get_etag_and_payload(&endpoint).unwrap(),
            Some(("validator".into(), "original".into()))
        );
    }
}

#[tokio::test]
async fn graphql_local_release_notifies_once_and_rejects_newer_rest_or_daily_snapshots() {
    let mut state = test_state();
    let hub = Arc::new(crate::events::EventHub::default());
    state.signals = crate::RuntimeSignals::with_hub(hub.clone());
    let mut events = hub.subscribe();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let id = "acme/tool";
    {
        let db = state.db().unwrap();
        let mut item = catalog_item(id, &[]);
        item.homepage = Some("https://example.org".into());
        db.upsert_custom_app_payload(&item).unwrap();
        db.mark_custom_app_collected(id).unwrap();
        state.catalog.sync_from_db(&db).unwrap();
    }
    let srv=serve(|_|Reply::ok(r#"{"data":{"r0":{"latestRelease":{"tagName":"v2","publishedAt":"2026-11-13T00:00:00Z"}}}}"#)).await;
    let targets = [UpdateTarget { id, asset: None }];
    for changed in [true, false] {
        let mut batch = UpdateBatch::new(&state, true, UpdateKind::Watched).unwrap();
        assert_eq!(
            batch
                .fetch(&state, Some(&srv.base), &targets)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            matches!(
                events.try_recv(),
                Ok(crate::events::CoreEvent::CatalogSynced)
            ),
            changed
        );
        assert!(events.try_recv().is_err());
        let db = state.db().unwrap();
        assert_eq!(db.pending_local_releases("2026-11-13").unwrap(), [id]);
        state.catalog.sync_from_db(&db).unwrap();
        assert_eq!(
            state.catalog.get_catalog_item(id).unwrap().default_version,
            "v2"
        );
    }
    for daily in [false, true] {
        let mut batch = UpdateBatch::new(&state, true, UpdateKind::Watched).unwrap();
        let newer_release = async {
            let db = state.db().unwrap();
            let mut newer = detail(id, "acme", "tool");
            newer.core.latest_version = "v3".into();
            db.save_app_detail(id, &newer).unwrap();
            if daily {
                let row = crate::db::local_releases::LocalRelease {
                    published_at: None,
                    id: id.into(),
                    stars: 1,
                    forks: 1,
                    tag: Some("v3".into()),
                    released_at: Some("2026-11-14".into()),
                };
                db.with_immediate_transaction(|| {
                    db.save_local_releases_in_tx(&[row], "2026-11-14", crate::now_secs() + 2)
                })
                .unwrap();
            } else {
                let url = crate::github::github_latest_release_endpoint("Acme", "Tool");
                db.save_etag(
                    &url,
                    "v3",
                    &release_json("v3", "tool.exe"),
                    crate::now_secs() + 1,
                )
                .unwrap();
            }
            state
                .catalog
                .apply_local_releases(db.list_local_library_items().unwrap());
        };
        let (rows, _) = tokio::join!(biased;
            batch.fetch(&state, Some(&srv.base), &targets),
            newer_release
        );
        assert!(rows.unwrap().is_empty());
        assert_eq!(
            state.catalog.get_catalog_item(id).unwrap().default_version,
            "v3"
        );
        assert!(state
            .db()
            .unwrap()
            .get_app_detail(id, Some(3600))
            .unwrap()
            .is_some());
        assert!(events.try_recv().is_err());
    }
}

#[tokio::test]
async fn delayed_detail_and_lightweight_cannot_restore_assets_after_graphql_rebuild() {
    for (mode, has_detail) in [
        ("200", true),
        ("304", true),
        ("200", false),
        ("probe", true),
    ] {
        let state = test_state();
        *state.github_token.lock().unwrap() = Some("fixture".into());
        let id = "acme/tool";
        let endpoint = crate::github::github_latest_release_endpoint("acme", "tool");
        let mut old = detail(id, "acme", "tool");
        old.releases[0].name = "tool.deb".into();
        old.releases[0].sha256 = Some("b".repeat(64));
        let mut raw: serde_json::Value =
            serde_json::from_str(&release_json("v1.0.0", "tool.deb")).unwrap();
        raw["assets"][0]["digest"] = format!("sha256:{}", "b".repeat(64)).into();
        let old_raw = raw.to_string();
        {
            let db = state.db().unwrap();
            if has_detail {
                db.save_app_detail(id, &old).unwrap();
                db.save_etag(&endpoint, "old", &old_raw, 1).unwrap();
            }
        }
        let (release, wait) = tokio::sync::watch::channel(false);
        let rest = crate::test_support::serve_concurrent(move |req| {
            let mut wait = wait.clone();
            let raw = raw.clone();
            async move {
                if !req.contains("/releases/latest") {
                    return Reply::status("404 Not Found");
                }
                wait.wait_for(|ready| *ready).await.unwrap();
                if mode == "304" || mode == "probe" {
                    assert!(req.to_ascii_lowercase().contains("if-none-match"));
                    Reply::status("304 Not Modified")
                } else {
                    Reply::ok(raw.to_string()).header("etag", "late")
                }
            }
        })
        .await;
        let manual=serve(|_|Reply::ok(serde_json::json!({"data":{"r0":{"latestRelease":{
            "tagName":"v1.0.0","description":"new","publishedAt":null,
            "releaseAssets":{"pageInfo":{"hasNextPage":false},"nodes":[{"name":"tool.deb","digest":format!("sha256:{}","a".repeat(64))}]}
        }}}}).to_string())).await;
        let (rejected, ()) = tokio::join!(biased;
            async {
                if mode=="probe" {
                    resolve_latest_release_lightweight(&state,github(&rest.base),id,true).await.is_err()
                }else{
                    resolve_app_detail_revalidated(&state,github(&rest.base),id).await.is_err()
                }
            },
            async {
                let mut batch=UpdateBatch::new(&state,true,UpdateKind::Installed).unwrap();
                assert_eq!(batch.fetch(&state,Some(&manual.base),&[UpdateTarget{id,asset:Some("tool.deb")}]).await.unwrap().len(),1);
                release.send(true).unwrap();
            }
        );
        assert!(rejected, "{mode}, cached {has_detail}");
        assert!(rest
            .requests()
            .iter()
            .any(|req| req.contains("/releases/latest")));
        if has_detail {
            let failed = serve(|req| {
                if req.contains("/releases/latest") {
                    assert!(!req.to_lowercase().contains("if-none-match"));
                }
                Reply::status("503 Unavailable")
            })
            .await;
            assert!(
                resolve_app_detail_revalidated(&state, github(&failed.base), id)
                    .await
                    .is_err()
            );
        }
        let db = state.db().unwrap();
        assert!(db.get_app_detail(id, Some(3600)).unwrap().is_none());
        assert_eq!(
            db.get_etag_and_payload(&endpoint).unwrap(),
            has_detail.then(|| ("old".into(), old_raw))
        );
        assert_eq!(
            db.release_evidence(id).unwrap().unwrap().digests["tool.deb"],
            "a".repeat(64)
        );
    }
}

#[tokio::test]
async fn graphql_accepts_validator_renewal_and_same_tag_statistics_during_request() {
    let state = test_state();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let id = "acme/tool";
    let url = crate::github::github_latest_release_endpoint("Acme", "Tool");
    {
        let db = state.db().unwrap();
        let mut item = catalog_item(id, &[]);
        item.homepage = Some("https://example.org".into());
        db.upsert_custom_app_payload(&item).unwrap();
        db.mark_custom_app_collected(id).unwrap();
        db.save_etag(&url, "old", &release_json("v1", "tool.exe"), 1)
            .unwrap();
        state.catalog.sync_from_db(&db).unwrap();
    }
    let srv = serve(|_| {
        Reply::ok(r#"{"data":{"r0":{"latestRelease":{"tagName":"v2","publishedAt":null}}}}"#)
    })
    .await;
    let mut batch = UpdateBatch::new(&state, true, UpdateKind::Watched).unwrap();
    let targets = [UpdateTarget { id, asset: None }];
    let (rows, ()) = tokio::join!(biased;
        batch.fetch(&state,Some(&srv.base),&targets),
        async {
            let db=state.db().unwrap();
            db.touch_etag(&url,2).unwrap();
            let row=crate::db::local_releases::LocalRelease{id:id.into(),stars:42,forks:6,tag:Some("v1".into()),released_at:Some("2026-11-13".into()), published_at:parse_rfc3339_unix("2026-11-13T00:00:00Z")};
            db.with_immediate_transaction(||db.save_local_releases_in_tx(&[row],"2026-11-13",3)).unwrap();
            state.catalog.apply_local_releases(db.list_local_library_items().unwrap());
        }
    );
    assert_eq!(rows.unwrap()[id].tag, "v2");
    let item = state.catalog.get_catalog_item(id).unwrap();
    assert_eq!((item.stars, item.forks), (42, 6));
    assert_eq!(item.default_version, "v2");
    assert_eq!(item.released_at, None);
    let rest = serve(|_| Reply::ok(release_json("v3", "tool.exe")).header("etag", "fresh")).await;
    let row = resolve_latest_release_lightweight(&state, github(&rest.base), id, true)
        .await
        .unwrap();
    assert_eq!(row.tag, "v3");
    let db = state.db().unwrap();
    state.catalog.sync_from_db(&db).unwrap();
    assert_eq!(
        state.catalog.get_catalog_item(id).unwrap().default_version,
        "v3"
    );
    assert_eq!(
        db.local_release_snapshot(id)
            .unwrap()
            .unwrap()
            .tag
            .as_deref(),
        Some("v3")
    );
}

#[tokio::test]
async fn anonymous_batch_rechecks_confirmed_release_before_final_commit() {
    let state = test_state();
    let id = "acme/tool";
    let srv = serve(|_| Reply::ok(release_json("v1", "tool.exe")).header("etag", "old")).await;
    let batch = UpdateBatch::new(&state, true, UpdateKind::Installed).unwrap();
    let checked = batch
        .resolve(&state, github(&srv.base), id, None)
        .await
        .unwrap();
    assert!(checked.remote_confirmed);
    let db = state.db().unwrap();
    assert!(batch.still_current(&db, id).unwrap());
    let new = ReleaseEvidence::from_rest(&release_json("v2", "tool.exe")).unwrap();
    db.confirm_release(id, &new, crate::now_secs()).unwrap();
    assert!(!batch.still_current(&db, id).unwrap());
}

#[tokio::test]
async fn withdrawal_from_platforms_and_updates_retires_all_release_projections() {
    for platform in [false, true] {
        let state = test_state();
        let id = "acme/tool";
        *state.github_token.lock().unwrap() = Some("fixture".into());
        {
            let db = state.db().unwrap();
            db.upsert_repo_card(&card(id, &["windows"], false)).unwrap();
            db.save_app_detail(id, &detail(id, "acme", "tool")).unwrap();
            db.watch_app(id, false).unwrap();
            db.set_watch_notified(id, "v1.0.0", 1).unwrap();
            db.confirm_release(
                id,
                &ReleaseEvidence {
                    tag: Some("v1.0.0".into()),
                    ..Default::default()
                },
                1,
            )
            .unwrap();
        }
        let server = serve(|_| {
            Reply::ok(
                r#"{"data":{"r0":{"isPrivate":false,"visibility":"PUBLIC","latestRelease":null}}}"#,
            )
        })
        .await;
        if platform {
            resolve_platforms_lite_batch(
                &state,
                github(&server.base),
                &[id.into()],
                true,
                RequestCredential::github(&state).unwrap(),
            )
            .await
            .unwrap();
        } else {
            let mut batch = UpdateBatch::new(&state, true, UpdateKind::Watched).unwrap();
            batch
                .fetch(
                    &state,
                    Some(&server.base),
                    &[UpdateTarget { id, asset: None }],
                )
                .await
                .unwrap();
            assert!(batch.withdrawn(id));
        }
        assert!(local_latest_release(&state, id, UpdateKind::Watched).is_none());
        let db = state.db().unwrap();
        assert!(db.get_pending_watch_notifications().unwrap().is_empty());
        assert!(db.release_evidence(id).unwrap().unwrap().tag.is_none());
        assert!(db.get_app_detail(id, Some(3600)).unwrap().is_none());
        let row = db.get_repo_card(id).unwrap().unwrap();
        assert!(row.confirmed_other && row.summary.core.platforms.is_empty());
        assert_eq!(row.summary.core.latest_version, "latest");
        assert_eq!(server.hits(), 1);
    }
}

#[test]
fn installed_local_release_keeps_only_matching_cached_notes() {
    let state = test_state();
    let id = "acme/tool";
    {
        let db = state.db().unwrap();
        db.save_app_detail(id, &detail(id, "acme", "tool")).unwrap();
        db.confirm_release(
            id,
            &ReleaseEvidence {
                tag: Some("v1.0.0".into()),
                ..Default::default()
            },
            1,
        )
        .unwrap();
    }
    let check = || local_latest_release(&state, id, UpdateKind::Installed).unwrap();
    assert_eq!(check().body, "## v1.0.0");
    state
        .db()
        .unwrap()
        .confirm_release(
            id,
            &ReleaseEvidence {
                tag: Some("v2".into()),
                ..Default::default()
            },
            2,
        )
        .unwrap();
    let next = check();
    assert_eq!(next.tag, "v2");
    assert!(next.body.is_empty());
}

#[tokio::test]
async fn split_release_keeps_source_identity_and_distinguishes_inaccessible_from_empty() {
    use crate::models::ReleaseStatus;
    let id = "yetone/cumora";
    for status in ["ok", "unknown", "empty", "partial", "denied"] {
        let state = test_state();
        let mut item = catalog_item(id, &[]);
        item.release_repo = Some("yetone/cumora-releases".into());
        item.released_at = Some("2020-01-01".into());
        state
            .catalog()
            .apply_remote_manifest(&state.db().unwrap(), &[item], None)
            .unwrap();
        let srv=serve(move |request|{
            if request.starts_with("GET /repos/yetone/cumora-releases/releases/latest ") {
                if status=="denied" {return Reply::status("403 Forbidden");}
                if status=="empty" || status=="unknown" {return Reply::status("404 Not Found");}
                let payload=serde_json::json!({
                    "id":494102258,"tag_name":"v0.21.1","published_at":"2026-08-02T01:20:00+08:00",
                    "html_url":"https://github.com/yetone/cumora-releases/releases/tag/v0.21.1","body":"release notes",
                    "assets":[{"id":22,"name":"Cumora-Setup-0.21.1.exe","size":20000000,
                    "browser_download_url":"https://github.com/yetone/cumora-releases/releases/download/v0.21.1/Cumora-Setup-0.21.1.exe"}]});
                let reply = Reply::ok(payload.to_string()).header("etag","r1");
                return if status=="partial" {reply.header("link",r#"<https://example.org>; rel="next""#)} else {reply};
            }
            if request.starts_with("GET /repos/yetone/cumora-releases/releases?") && status=="empty" {return Reply::ok("[]");}
            if request.starts_with("GET /repos/yetone/cumora ") {return Reply::ok(r#"{"stargazers_count":99,"private":false,"license":{"spdx_id":"MIT"}}"#);}
            if request.contains("/readme ") {return Reply::ok("# Source");}
            Reply::status("404 Not Found")
        }).await;
        let got = resolve_app_detail(&state, github(&srv.base), id, true)
            .await
            .unwrap();
        assert_eq!(got.core.id, id);
        assert_eq!(got.core.stars, 99);
        assert!(!srv.requests().join("").contains("/cumora/releases/"));
        let record = got.release.as_ref().unwrap();
        assert_eq!(record.repo, "yetone/cumora-releases");
        if status == "ok" {
            assert_eq!(record.id.as_deref(), Some("494102258"));
            assert_eq!(got.core.latest_version, "v0.21.1");
            assert_eq!(got.core.released_at.as_deref(), Some("2026-08-01"));
            assert_eq!(got.changelog, "release notes");
            assert_eq!(got.releases[0].name, "Cumora-Setup-0.21.1.exe");
            assert!(record.page.as_ref().unwrap().ends_with("/tag/v0.21.1"));
            let cached = resolve_app_detail(&state, github(&srv.base), id, false)
                .await
                .unwrap();
            assert_eq!(cached.release.unwrap().id, record.id);
        } else {
            assert_eq!(
                record.status,
                if status == "empty" {
                    ReleaseStatus::Empty
                } else {
                    ReleaseStatus::Unavailable
                },
                "{status}"
            );
            assert!(got.core.latest_version.is_empty() && got.releases.is_empty());
        }
    }
}

#[tokio::test]
async fn split_same_tag_late_response_cannot_restore_an_old_source_or_etag() {
    let state = test_state();
    let id = "yetone/cumora";
    let set = |target: &str| {
        let mut item = catalog_item(id, &[]);
        item.release_repo = Some(target.into());
        state
            .catalog()
            .apply_remote_manifest(&state.db().unwrap(), &[item], None)
            .unwrap();
    };
    set("org/first");
    let (start, mut requested) = tokio::sync::watch::channel(false);
    let (release, wait) = tokio::sync::watch::channel(false);
    let server = crate::test_support::serve_concurrent(move |req| {
        let mut wait = wait.clone();
        let start = start.clone();
        async move {
            if !req.contains("/releases/latest") {
                return Reply::status("404 Not Found");
            }
            let first = req.contains("/org/first/");
            if first {
                start.send_replace(true);
                wait.wait_for(|ready| *ready).await.unwrap();
            }
            Reply::ok(
                serde_json::json!({"id":if first{1}else{2},"tag_name":"v1","assets":[]})
                    .to_string(),
            )
            .header("etag", if first { "first" } else { "second" })
        }
    })
    .await;
    let (late, ()) = tokio::join!(
        resolve_app_detail(&state, github(&server.base), id, true),
        async {
            requested.wait_for(|ready| *ready).await.unwrap();
            set("org/second");
            let current = resolve_app_detail(&state, github(&server.base), id, true)
                .await
                .unwrap();
            assert_eq!(current.release.unwrap().id.as_deref(), Some("2"));
            release.send_replace(true);
        }
    );
    assert!(late.is_err());
    let db = state.db().unwrap();
    assert!(db
        .get_etag(&crate::github::github_latest_release_endpoint(
            "org", "first"
        ))
        .unwrap()
        .is_none());
    assert_eq!(
        db.release_evidence(id)
            .unwrap()
            .unwrap()
            .release_id
            .as_deref(),
        Some("2")
    );
}

#[tokio::test]
async fn split_rolling_tag_is_never_replaced_by_catalog_snapshot() {
    let state = test_state();
    let id = "o/tool";
    let mut item = catalog_item(id, &[]);
    item.default_version = "v1".into();
    item.released_at = Some("2025-02-03".into());
    item.release_repo = Some("o/builds".into());
    state
        .catalog()
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    let srv = serve(|req| {
        if req.contains("/releases/latest") {
            Reply::ok(r#"{"id":1,"tag_name":"latest","assets":[]}"#)
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;
    for force in [true, false] {
        let detail = resolve_app_detail(&state, github(&srv.base), id, force)
            .await
            .unwrap();
        assert_eq!(detail.core.latest_version, "latest");
        assert_eq!(detail.core.released_at, None);
        let row = state.catalog().get_catalog_item(id).unwrap();
        assert_eq!(row.default_version, "v1");
        assert_eq!(row.released_at.as_deref(), Some("2025-02-03"));
        state.catalog().sync_from_db(&state.db().unwrap()).unwrap();
    }
}

#[tokio::test]
async fn split_checksum_uses_only_the_release_repositories_manifest() {
    let state = test_state();
    let id = "org/source";
    let mut item = catalog_item(id, &[]);
    item.release_repo = Some("org/builds".into());
    state
        .catalog()
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    let checksums = serve(|req| {
        let byte = if req.starts_with("GET /builds/SHA256SUMS ") {
            "ab"
        } else {
            "cd"
        };
        Reply::ok(format!("{}  tool.zip\n", byte.repeat(32)))
    })
    .await;
    let root = checksums.base.clone();
    let api = serve(move |req| {
        if req.contains("/releases/latest") {
            let repo = if req.contains("/org/builds/") {"builds"} else {"source"};
            let response = serde_json::json!({"id":2,"tag_name":"v2","assets":[
                {"id":31,"name":"tool.zip","size":20000000,"browser_download_url":format!("{root}/{repo}/tool.zip")},
                {"id":32,"name":"SHA256SUMS","size":80,"browser_download_url":format!("{root}/{repo}/SHA256SUMS")}
            ]});
            Reply::ok(response.to_string())
        } else {Reply::status("404 Not Found")}
    }).await;
    let detail = resolve_app_detail(&state, github(&api.base), id, true)
        .await
        .unwrap();
    assert_eq!(detail.releases[0].sha256, Some("ab".repeat(32)));
    assert_eq!(checksums.hits(), 1);
    assert!(checksums.requests()[0].starts_with("GET /builds/SHA256SUMS "));
    assert!(!api
        .requests()
        .iter()
        .any(|req| req.contains("/org/source/releases/")));
}

#[tokio::test]
async fn split_old_same_repo_detail_bypasses_ttl_and_remains_stale_offline() {
    let state = test_state();
    let id = "acme/tool";
    state
        .db()
        .unwrap()
        .save_app_detail(id, &detail(id, "acme", "tool"))
        .unwrap();
    let offline = serve(|_| Reply::status("503 Unavailable")).await;
    let old = resolve_app_detail(&state, github(&offline.base), id, false)
        .await
        .unwrap();
    assert_eq!(old.is_stale, Some(true));
    assert_eq!(old.core.latest_version, "v1.0.0");
    assert!(offline.hits() > 0);
    let server = serve(|req| {
        if req.contains("/releases/latest") {
            Reply::ok(r#"{"id":2,"tag_name":"v2","assets":[]}"#)
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;
    let fresh = resolve_app_detail(&state, github(&server.base), id, false)
        .await
        .unwrap();
    assert_eq!(fresh.release.unwrap().id.as_deref(), Some("2"));
    assert_eq!(fresh.core.latest_version, "v2");
}

#[tokio::test]
async fn split_private_release_survives_public_source_etag_until_logout() {
    let state = test_state();
    let id = "acme/tool";
    let mut item = catalog_item(id, &[]);
    item.release_repo = Some("acme/builds".into());
    state
        .catalog
        .apply_remote_manifest(&state.db().unwrap(), &[item], None)
        .unwrap();
    *state.github_token.lock().unwrap() = Some("fixture".into());
    let server = serve(|req| {
        if req.contains("/releases/latest") {
            Reply::ok(r#"{"id":1,"tag_name":"secret","assets":[]}"#).header("etag", "private-rel")
        } else if req.starts_with("GET /repos/acme/tool ") {
            Reply::ok(r#"{"private":false}"#).header("etag", "public-src")
        } else {
            Reply::status("404 Not Found")
        }
    })
    .await;
    for force in [true, false] {
        let got = resolve_app_detail(&state, github(&server.base), id, force)
            .await
            .unwrap();
        assert!(got.is_private);
    }
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|r| r.contains("/releases/latest"))
            .count(),
        1
    );
    let db = state.db().unwrap();
    assert!(db.get_app_detail(id, None).unwrap().unwrap().is_private);
    crate::oauth::revoke_oauth_session(
        state.catalog_ctx(),
        &db,
        &state.github_token,
        crate::oauth::RevokeReason::ManualLogout,
    )
    .unwrap();
    assert!(db.get_app_detail(id, None).unwrap().is_none());
    assert!(db.release_evidence(id).unwrap().is_none());
    assert!(db
        .get_etag(&crate::github::github_latest_release_endpoint(
            "acme", "builds"
        ))
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn split_draft_and_empty_probe_401_only_revoke_the_sending_session() {
    for draft in [true, false] {
        for late in [false, true] {
            let (quota, _) = tokio::sync::mpsc::unbounded_channel();
            let (auth, mut notices) = tokio::sync::mpsc::unbounded_channel();
            let signals = crate::RuntimeSignals::with_channels(Arc::default(), quota, auth);
            signals.replace_oauth_session(Some("fixture"));
            let generation = signals.auth_generation();
            let change = signals.clone();
            let server = serve(move |_| {
                if late {
                    change.replace_oauth_session(Some("fixture"));
                }
                Reply::status("401 Unauthorized")
            })
            .await;
            signals
                .scope_request(generation, async {
                    if draft {
                        assert!(crate::github::detail_fetch::draft_release(
                            &catalog_item("acme/tool", &[]),
                            Some("fixture"),
                            Some(&server.base)
                        )
                        .await
                        .is_err());
                    } else {
                        assert!(crate::github::release_fetch::confirmed_empty(
                            &crate::shared_http_client(),
                            &crate::github::github_latest_release_endpoint("acme", "tool"),
                            Some(&server.base),
                            &crate::github::http::token_headers(Some("fixture")),
                            None
                        )
                        .await
                        .is_err());
                    }
                })
                .await;
            assert_eq!(notices.try_recv().ok(), (!late).then_some(generation));
        }
    }
}

#[tokio::test]
async fn split_rest_withdrawal_clears_local_date_and_notifies_all_readers() {
    for mode in ["detail", "platforms", "updates"] {
        let mut state = test_state();
        let hub = Arc::new(crate::events::EventHub::default());
        state.signals = crate::RuntimeSignals::with_hub(hub.clone());
        let mut events = hub.subscribe();
        let id = "acme/tool";
        let mut item = catalog_item(id, &[]);
        item.release_repo = Some("acme/binaries".into());
        item.homepage = Some("https://example.org".into());
        item.default_version = "manual".into();
        {
            let db = state.db().unwrap();
            db.upsert_custom_app_payload(&item).unwrap();
            db.mark_custom_app_collected(id).unwrap();
            db.patch_local_release_version(id, Some("v2"), Some("2026-05-06"), 1, (1, 1))
                .unwrap();
            state.catalog.sync_from_db(&db).unwrap();
        }
        assert_eq!(
            state.catalog.get_catalog_item(id).unwrap().default_version,
            "v2"
        );
        let server = serve(|req| {
            if req.contains("/releases?") {
                Reply::ok("[]")
            } else {
                Reply::status("404 Not Found")
            }
        })
        .await;
        let sources = github(&server.base);
        match mode {
            "detail" => {
                resolve_app_detail(&state, sources, id, true).await.unwrap();
            }
            "platforms" => {
                resolve_platforms_lite(&state, sources, id, true)
                    .await
                    .unwrap();
            }
            _ => {
                assert!(
                    resolve_latest_release_lightweight(&state, sources, id, true)
                        .await
                        .is_err()
                );
            }
        }
        let current = state.catalog.get_catalog_item(id).unwrap();
        assert_eq!(current.default_version, "manual", "{mode}");
        assert_eq!(current.released_at, None, "{mode}");
        assert!(
            matches!(
                events.try_recv(),
                Ok(crate::events::CoreEvent::CatalogSynced)
            ),
            "{mode}"
        );
    }
}
