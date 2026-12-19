use serde_json::{json, Value};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

#[test]
fn packaged_legacy_route_or_candidate_ipc_cannot_handoff_without_a_core_offer() {
    let work = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut options = BootstrapOptions::new(runtime.handle().clone());
    options.background_tasks = false;
    options.init_logger = false;
    options.register_protocol = false;
    options.data_dir = Some(work.path().to_path_buf());
    let core = runtime.block_on(async { CoreRuntime::bootstrap(options).unwrap() });
    let app = mock_builder()
        .manage(core)
        .invoke_handler(tauri::generate_handler![
            yezi_lib::commands::client_update_check,
            yezi_lib::commands::client_update_download,
            yezi_lib::commands::client_update_cancel,
            yezi_lib::commands::client_update_restart,
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let invoke = |name: &str, args: Value| {
        get_ipc_response(
            &window,
            tauri::webview::InvokeRequest {
                cmd: name.to_string(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: if cfg!(target_os = "windows") {
                    "http://tauri.localhost"
                } else {
                    "tauri://localhost"
                }
                .parse()
                .unwrap(),
                body: tauri::ipc::InvokeBody::Json(args),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
    };

    let release_config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    assert_eq!(release_config["bundle"]["createUpdaterArtifacts"], true);
    assert_eq!(
        release_config["plugins"]["updater"]["endpoints"][0]
            .as_str()
            .unwrap()
            .rsplit('/')
            .next(),
        Some("latest-cn.json")
    );

    if cfg!(feature = "core-client-update") {
        // Candidate still requires a server-discovered offer owned by this runtime.
        // No real URL is requested and no process is restarted.
        let error = invoke(
            "client_update_download",
            json!({
                "offerId": 99, "onProgress": "__CHANNEL__:77",
            }),
        )
        .unwrap_err();
        assert!(error.as_str().unwrap().contains("客户端更新"));
        assert!(invoke("client_update_restart", json!({}))
            .unwrap_err()
            .as_str()
            .unwrap()
            .contains("没有等待重启"));
    } else {
        let response = invoke("client_update_check", json!({}))
            .unwrap()
            .deserialize::<Value>()
            .unwrap();
        assert_eq!(response, json!({"kind": "legacy"}));
        let error = invoke(
            "client_update_download",
            json!({
                "offerId": 99, "onProgress": "__CHANNEL__:77",
            }),
        )
        .unwrap_err();
        assert!(error.as_str().unwrap().contains("not enabled"));
    }
    let response = invoke("client_update_cancel", json!({"offerId": 99}))
        .unwrap()
        .deserialize::<bool>()
        .unwrap();
    assert!(!response);
    assert!(!work.path().join("cache/self-update").exists());
}
