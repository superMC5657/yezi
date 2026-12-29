//! Deterministic public evidence for the fixed-client tests. No alternative provider is installed.
use super::*;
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
