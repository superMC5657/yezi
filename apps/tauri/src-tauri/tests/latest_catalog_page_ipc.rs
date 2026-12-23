use serde_json::{json, Value};
use tauri::test::{
    get_ipc_response, mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY,
};
use time::{Duration, OffsetDateTime};
use yezi_core::github::CatalogItem;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};
use yezi_core::services::FeedPage;
use yezi_lib::commands;

fn invoke_latest(
    window: &tauri::WebviewWindow<MockRuntime>,
    body: Value,
) -> Result<FeedPage, Value> {
    let origin = if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    get_ipc_response(
        window,
        tauri::webview::InvokeRequest {
            cmd: "get_latest_catalog_apps".into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: origin.parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
    )
    .map(|body| body.deserialize().unwrap())
}

#[test]
fn latest_catalog_page_preserves_flat_args_assets_and_read_error_over_ipc() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let data = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(runtime.handle().clone());
    opts.data_dir = Some(data.path().into());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    let core = runtime.block_on(async { CoreRuntime::bootstrap(opts).unwrap() });

    let icon = "https://example.invalid/latest.svg";
    let now = OffsetDateTime::now_utc();
    let item = |repo: &str, age: i64| -> CatalogItem {
        serde_json::from_value(json!({
            "id": format!("fixture/{repo}"), "name": repo, "owner": "fixture", "repo": repo,
            "icon": icon, "icon_bg": "", "description": "", "category": "developer",
            "category_name": "Developer", "aliases": [], "default_version": "1",
            "added_at": (now - Duration::days(age)).date().to_string(),
            // Release dates run opposite to added dates, so the two orders cannot be confused.
            "released_at": (now - Duration::days(16 - age)).date().to_string(),
            "license": "MIT", "stars": 1, "forks": 0, "is_verified": true,
            "platforms": ["linux"], "identifiers": {}
        }))
        .unwrap()
    };
    core.state.catalog.update_items(vec![
        item("same-day", 0),
        item("newest", 2),
        item("filtered-out", 4),
        item("older", 6),
        item("too-old", 16),
    ]);
    let app = mock_builder()
        .manage(core.clone())
        .invoke_handler(tauri::generate_handler![commands::get_latest_catalog_apps])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();

    // maxDays takes precedence over the legacy sinceDays; all six fields remain flat.
    let page = invoke_latest(
        &window,
        json!({
            "sinceDays": 0, "minDays": 1, "maxDays": 10, "page": 2, "perPage": 1,
            "allowedIds": ["FIXTURE/NEWEST", "fixture/older"]
        }),
    )
    .unwrap();
    assert_eq!(page.total, 2);
    assert!(!page.has_more);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].core.id, "fixture/older");
    assert_eq!(
        page.matched_ids.unwrap(),
        ["fixture/newest", "fixture/filtered-out", "fixture/older"]
    );

    let legacy = invoke_latest(&window, json!({"sinceDays": 3})).unwrap();
    assert_eq!(legacy.total, 2);
    assert_eq!(legacy.items[1].core.id, "fixture/newest");
    // Catalog summary projection admits remote icon hints, not filesystem paths.
    assert_eq!(legacy.items[1].core.icon, icon);

    let released = invoke_latest(
        &window,
        json!({"recentReleases": true, "minDays": 1, "maxDays": 2}),
    )
    .unwrap();
    assert_eq!(released.total, 1);
    assert_eq!(released.items[0].core.id, "fixture/too-old");
    assert_eq!(
        released.items[0].core.released_at.as_deref(),
        Some(now.date().to_string().as_str())
    );

    core.state
        .db()
        .unwrap()
        .conn()
        .execute_batch("DROP TABLE update_rules")
        .unwrap();
    let error = invoke_latest(&window, json!({})).unwrap_err();
    assert!(error.as_str().unwrap().starts_with("读取隐藏规则失败:"));
}

#[test]
fn latest_catalog_page_without_managed_core_rejects_the_ipc_request() {
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![commands::get_latest_catalog_apps])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let error = invoke_latest(&window, json!({})).unwrap_err();
    assert_eq!(error.as_str(), Some("核心运行时尚未初始化"));
}
