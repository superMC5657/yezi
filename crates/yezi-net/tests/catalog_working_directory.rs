use yezi_net::config::{embedded_catalog_json, ProjectConfig};

// 单独的集成测试进程隔离工作目录，避免影响并行运行的配置测试。
#[test]
fn default_catalog_prefers_working_directory_then_embedded_seed() {
    let original = std::env::current_dir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();

    let catalog = ProjectConfig::default().catalog;
    assert_eq!(catalog.local_path, "catalog.json");
    assert_eq!(catalog.resolve_local_path(), None);
    assert_eq!(catalog.load_catalog_json(), embedded_catalog_json());

    std::fs::write("catalog.json", r#"[{"id":"local/example"}]"#).unwrap();
    let items = catalog.load_catalog_items::<serde_json::Value>().unwrap();
    assert_eq!(items, vec![serde_json::json!({"id": "local/example"})]);

    std::env::set_current_dir(original).unwrap();
}
