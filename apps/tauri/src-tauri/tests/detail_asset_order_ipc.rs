#[path = "../../../../tests/fixtures/domain27_detail.rs"]
mod fixture;

use serde_json::{json, Value};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};

#[test]
fn detail_command_preserves_projected_flat_order_and_identity() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (core, raw) = fixture::seed(&runtime, dir.path());
    let app = mock_builder()
        .manage(core)
        .invoke_handler(tauri::generate_handler![
            yezi_lib::commands::get_app_details
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let wire: Value = get_ipc_response(
        &window,
        tauri::webview::InvokeRequest {
            cmd: "get_app_details".into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: if cfg!(target_os = "windows") {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            }
            .parse()
            .unwrap(),
            body: tauri::ipc::InvokeBody::Json(json!({"id": fixture::ID, "forceRefresh": false})),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
    )
    .unwrap()
    .deserialize()
    .unwrap();
    fixture::assert_projected(&wire, &raw);
}
