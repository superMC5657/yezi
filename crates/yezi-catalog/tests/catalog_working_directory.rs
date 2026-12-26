use yezi_catalog::github::{CatalogItem, CatalogService};
use yezi_db::catalog::embedded_catalog_json;
use yezi_db::Database;
use yezi_net::config::ProjectConfig;

// 单独的集成测试进程隔离工作目录，避免影响并行运行的配置测试。
#[test]
fn working_directory_cannot_replace_the_embedded_catalog() {
    let original = std::env::current_dir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut seed: Vec<CatalogItem> = serde_json::from_str(embedded_catalog_json()).unwrap();
    let mut local = seed.pop().unwrap();
    local.id = "local/example".into();
    local.owner = "local".into();
    local.repo = "example".into();
    local.license = "MIT".into();
    std::fs::write(
        dir.path().join("catalog.json"),
        serde_json::to_vec(&[local]).unwrap(),
    )
    .unwrap();
    std::env::set_current_dir(dir.path()).unwrap();

    let catalog = CatalogService::new();
    let db = Database::open_in_memory().unwrap();
    let official = ProjectConfig::default().catalog.default_source_url;
    let service = CatalogService::new_empty();
    db.with_immediate_transaction(|| service.reconcile_sources(&db, Some(&official), &[], &[]))
        .unwrap();
    let snapshot = db.catalog_snapshot(&official).unwrap().unwrap();
    std::env::set_current_dir(original).unwrap();

    assert!(!catalog.is_cataloged("local/example"));
    assert!(snapshot.trusted);
    assert_eq!(snapshot.items.len(), catalog.get_catalog_count());
    assert!(!snapshot.items.iter().any(|item| item.id == "local/example"));
}
