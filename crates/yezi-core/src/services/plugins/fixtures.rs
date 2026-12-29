//! Deterministic public evidence for the fixed-client tests. No alternative provider is installed.
use super::*;
pub mod market;
use crate::{
    db::UpdateCheckRow,
    github::CatalogItem,
    models::{AppDetail, InstalledApp, UpdateItem},
};
use serde_json::json;

pub fn seed(rt: &CoreRuntime) -> [Reference; 2] {
    let id = "acme/widget";
    let item: CatalogItem = serde_json::from_value(json!({
        "id":id,"owner":"acme","repo":"widget","name":"Widget","icon":"","icon_bg":"",
        "description":"Sample application","category":"dev","category_name":"Tools",
        "aliases":[],"default_version":"2.0.0","license":"MIT","stars":0,"forks":0,
        "is_verified":false,"platforms":["Windows","Linux"]
    }))
    .unwrap();
    let original = "Sample README for the selected application.";
    let changes = "v2.1 drops Windows 7 support. Back up config.toml before upgrading. Run `yezi-demo migrate` once.";
    let detail = AppDetail {
        core: item.to_summary().core,
        changelog: String::new(),
        readme_markdown: original.into(),
        readme_variants: None,
        release_target: None,
        release: None,
        releases: Vec::new(),
        cached_at: None,
        is_private: false,
        is_stale: None,
    };
    let record:InstalledApp=serde_json::from_value(json!({
        "app_id":id,"app_name":"Widget","version":"1.0.0","installed_at":1,"install_method":"portable_zip",
        "install_path":rt.state.data_dir.join("fixture"),"asset_name":"widget","asset_sha256":""
    })).unwrap();
    let update:UpdateItem=serde_json::from_value(json!({
        "app_id":id,"app_name":"Widget","current_version":"1.0.0","latest_version":"2.0.0","changelog":changes,
        "release_target":{"app_id":id,"repo":id,"id":"42","tag":"2.0.0"}
    })).unwrap();
    let now = crate::now_secs();
    rt.state.catalog.update_items(vec![item]);
    let db = rt.state.db().unwrap();
    db.save_app_detail(id, &detail).unwrap();
    db.save_installed_app(&record).unwrap();
    db.save_update_check(&UpdateCheckRow {
        item: update.into(),
        checked_at: now,
        build_changed: None,
        published_at: None,
        has_update: true,
    })
    .unwrap();
    db.save_etag(
        &yezi_model::github_meta::github_repo_endpoint("acme", "widget"),
        "fixture",
        &json!({"full_name":id,"private":false,"visibility":"public"}).to_string(),
        now,
    )
    .unwrap();
    drop(db);
    [(Kind::Readme, original), (Kind::Changelog, changes)].map(|(kind, text)| {
        rt.plugin_reference(Reference {
            app_id: id.into(),
            kind,
            language: String::new(),
            digest: crate::sha256_digest_hex(text.as_bytes()),
            release_id: (kind == Kind::Changelog).then(|| "42".into()),
            tag: (kind == Kind::Changelog).then(|| "2.0.0".into()),
        })
        .unwrap()
    })
}

/// A source manifest, split releases and deliberately different private/local data.
pub fn seed_catalog(rt: &CoreRuntime, release: &str) {
    use crate::github::catalog_service::{CatalogSnapshot, CatalogVia};
    let sample = |repo: &str, name: &str, license: &str| -> CatalogItem {
        serde_json::from_value(json!({"id":format!("sample/{repo}"),"owner":"sample","repo":repo,"name":name,
            "icon":"","icon_bg":"","description":format!("Public {name}"),"category":"dev","category_name":"Tools",
            "aliases":[],"default_version":"1.5","license":license,"stars":0,"forks":0,"is_verified":true,"platforms":[]})).unwrap()
    };
    let mut first = sample("one", "甲", "MIT");
    first.platforms = vec!["windows".into(), "linux".into()];
    first.release_repo = Some(release.into());
    let config = crate::config::ProjectConfig::default();
    let url = config.catalog.default_source_url;
    let snapshot = CatalogSnapshot {
        url: url.clone(),
        etag: None,
        via: CatalogVia::Direct,
        items: vec![
            first,
            sample("two", "乙", "MPL-2.0"),
            sample("three", "丙", "NOASSERTION"),
            sample("private", "PRIVATE", "MIT"),
        ],
    };
    let mut edit = sample("one", "PRIVATE-LOCAL", "PRIVATE-LICENSE");
    edit.release_repo = Some(release.into());
    edit.description = "PRIVATE-DESCRIPTION".into();
    let db = rt.state.db().unwrap();
    let projection = db
        .with_immediate_transaction(|| {
            rt.state
                .catalog
                .reconcile_sources(&db, Some(&url), &[], &[snapshot])?;
            db.upsert_catalog_item_in_tx(&edit, &url)?;
            rt.state.catalog.read_projection(&db)
        })
        .unwrap();
    rt.state.catalog.publish_projection(projection);
    db.upsert_custom_app_payload(&sample("draft", "PRIVATE-DRAFT", "MIT"))
        .unwrap();
    db.add_favorite("sample/three", true).unwrap();
    let installed:InstalledApp=serde_json::from_value(json!({
        "app_id":"sample/three","app_name":"PRIVATE-NAME","version":"PRIVATE-VERSION",
        "installed_at":1,"install_method":"portable_zip","install_path":rt.state.data_dir.join("PRIVATE-PATH"),
        "asset_name":"local","asset_sha256":""
    })).unwrap();
    db.save_installed_app(&installed).unwrap();
    db.save_launchpad_feed_cache(
        "https://fixture.invalid/feed",
        r#"{"items":[{"id":"sample/launchpad","name":"PRIVATE-WORK"}]}"#,
    )
    .unwrap();
    let now = crate::now_secs();
    for repo in ["sample/one", "sample/private", release] {
        let (owner, name) = repo.split_once('/').unwrap();
        db.save_etag(
            &yezi_model::github_meta::github_repo_endpoint(owner, name),
            "fixture",
            &json!({"full_name":repo,"private":repo=="sample/private"}).to_string(),
            now,
        )
        .unwrap();
        db.save_etag(&yezi_model::github_meta::github_latest_release_endpoint(owner,name),"fixture",
            &json!({"id":42,"tag_name":if repo==release{"2.1"}else{"1.5"},"draft":false,"prerelease":false}).to_string(),now).unwrap();
    }
}

pub fn provision_runtime(rt: &CoreRuntime) {
    let info = rt.plugins.snapshot().runtime;
    let dest = rt
        .state
        .data_dir
        .join("plugins")
        .join(rt.channel.as_str())
        .join("runtime")
        .join(info.version);
    std::fs::create_dir_all(&dest).unwrap();
    let source = std::env::var_os("YEZI_TEST_BUN_EXE").unwrap();
    let pin = crate::config::ProjectConfig::default().plugins;
    assert_eq!(
        crate::sha256_digest_hex(&std::fs::read(&source).unwrap()),
        pin["windows-x86_64"]["binary"].as_str().unwrap()
    );
    std::fs::copy(source, dest.join("bun.exe")).unwrap();
}
