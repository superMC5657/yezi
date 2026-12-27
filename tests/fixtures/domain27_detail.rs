//! A current SQLite detail row in deliberately reversed (legacy) order.
use serde_json::{json, Value};
use std::{path::Path, sync::Arc};
use yezi_core::models::AppDetail;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

pub const ID: &str = "domain27/ordered";

pub fn seed(runtime: &tokio::runtime::Runtime, dir: &Path) -> (Arc<CoreRuntime>, AppDetail) {
    let mut options = BootstrapOptions::new(runtime.handle().clone());
    options.background_tasks = false;
    options.init_logger = false;
    options.register_protocol = false;
    options.data_dir = Some(dir.to_path_buf());
    let core = runtime.block_on(async { CoreRuntime::bootstrap(options).unwrap() });
    let specs = [
        ("ordered-windows-x86_64.zip", "windows", "portable_zip"),
        ("ordered-linux-x86_64.tar.gz", "linux", "portable_tarball"),
        ("ordered-linux-x86_64.deb", "linux", "deb"),
        ("ordered-linux-x86_64.AppImage", "linux", "appimage"),
    ];
    let releases: Vec<_> = specs
        .iter()
        .enumerate()
        .map(|(i, (name, os, kind))| {
            json!({
                "upstream_id": (9_007_199_254_740_993u64 + i as u64).to_string(),
                "name": name, "download_url": format!("https://assets.example.invalid/{name}"),
                "os": os, "kind": kind, "arch": "x64", "size_bytes": 24 * 1024 * 1024,
                "sha256": format!("{i:064x}"), "recommended": i == 0,
            })
        })
        .collect();
    let raw: AppDetail = serde_json::from_value(json!({
        "id": ID, "owner": "domain27", "repo": "ordered", "name": "Ordered",
        "description": "", "icon": "", "icon_bg": "", "stars": 0, "forks": 0, "license": "MIT",
        "release": {"repo": ID, "id": "R1", "status": "available"},
        "latest_version": "1.0.0", "category": "external", "category_name": "",
        "is_verified": false, "platforms": ["windows", "linux"],
        "forge": "github", "forge_host": "github.com",
        "homepage": "https://www.github.com:443/domain27/Or%64ered.git/#download",
        "changelog": "", "readme_markdown": "", "releases": releases,
    }))
    .unwrap();
    core.state.db().unwrap().save_app_detail(ID, &raw).unwrap();
    (core, raw)
}

pub fn assert_projected(wire: &Value, raw: &AppDetail) {
    assert_eq!(wire["id"], ID);
    assert_eq!(wire["homepage"], raw.core.homepage.as_deref().unwrap());
    assert!(
        wire["cached_at"].is_number(),
        "the real SQLite detail must be a TTL hit"
    );
    assert_ne!(wire["is_stale"], true);
    let rows = wire["releases"].as_array().unwrap();
    assert_eq!(rows.len(), raw.releases.len());
    for row in rows {
        assert!(row.get("assets").is_none(), "the release DTO stays flat");
        let name = row["name"].as_str().unwrap();
        let source = raw.releases.iter().find(|r| r.name == name).unwrap();
        assert_eq!(row["upstream_id"], source.upstream_id.as_deref().unwrap());
        assert_eq!(row["sha256"], source.sha256.as_deref().unwrap());
        assert_eq!(row["download_url"], source.download_url);
        assert!(
            row["actions"].is_object(),
            "local actions are authoritative"
        );
    }
    assert!(rows.iter().filter(|r| r["recommended"] == true).count() <= 1);
    let names = rows
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    eprintln!("YEZI27_WIRE_ORDER {names:?}");
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        assert_eq!(
            names,
            [
                "ordered-linux-x86_64.AppImage",
                "ordered-linux-x86_64.deb",
                "ordered-linux-x86_64.tar.gz",
                "ordered-windows-x86_64.zip",
            ]
        );
        assert_eq!(rows[3]["actions"]["install"], "wrong_platform");
        assert_eq!(rows[0]["recommended"], true);
    }
}
