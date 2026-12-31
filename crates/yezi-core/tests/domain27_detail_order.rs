#![cfg(yezi_desktop)]

#[path = "../../../tests/fixtures/domain27_detail.rs"]
mod fixture;

#[test]
fn public_core_detail_projects_assets_from_legacy_order() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (core, raw) = fixture::seed(&runtime, dir.path());
    let detail = runtime
        .block_on(core.detail().get_app_details(fixture::ID, false))
        .unwrap();
    fixture::assert_projected(&serde_json::to_value(detail).unwrap(), &raw);
}
