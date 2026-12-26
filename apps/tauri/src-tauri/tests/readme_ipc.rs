use serde_json::{json, Value};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};

#[test]
fn readme_command_projects_scoped_links_and_headings() {
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![yezi_lib::commands::prepare_readme])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let doc: Value = get_ipc_response(
        &window,
        tauri::webview::InvokeRequest {
            cmd: "prepare_readme".into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: if cfg!(target_os = "windows") {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            }
            .parse()
            .unwrap(),
            body: tauri::ipc::InvokeBody::Json(json!({
                "markdown":"## 安装\n\n## 安装\n\n[docs](docs/help.md#info) :rocket:",
                "owner":"o","repo":"r","forgeHost":"gitlab.com","dark":true
            })),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
    )
    .unwrap()
    .deserialize()
    .unwrap();
    assert_eq!(doc["headings"][1]["id"], "安装-1");
    assert!(doc["markdown"]
        .as_str()
        .unwrap()
        .ends_with("[docs](https://gitlab.com/o/r/-/blob/HEAD/docs/help.md#info) 🚀"));
}
