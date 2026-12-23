use serde_json::{json, Value};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

#[test]
fn grouped_startup_and_platform_batch_use_actual_mock_webview_handlers() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut options = BootstrapOptions::new(runtime.handle().clone());
    options.background_tasks = false;
    options.init_logger = false;
    options.register_protocol = false;
    options.data_dir = Some(dir.path().to_path_buf());
    let core = runtime.block_on(async { CoreRuntime::bootstrap(options).unwrap() });
    let ids = (0..20)
        .map(|index| format!("startup-fixture/app-{index}"))
        .collect::<Vec<_>>();
    {
        let db = core.state.db().unwrap();
        db.set_setting("language", "en-US").unwrap();
        db.add_favorite(&ids[1], false).unwrap();
        for (index, id) in ids.iter().enumerate() {
            let (owner, repo) = id.split_once('/').unwrap();
            let platforms = if index == 0 {
                vec![]
            } else {
                vec!["linux".into()]
            };
            db.patch_repo_card_platforms(id, owner, repo, &platforms, None, index == 0)
                .unwrap();
        }
    }
    let app = mock_builder()
        .manage(core)
        .invoke_handler(tauri::generate_handler![
            yezi_lib::commands::get_startup_snapshot,
            yezi_lib::commands::check_for_updates,
            yezi_lib::commands::check_watched_updates,
            yezi_lib::commands::get_platforms_lite_batch,
            yezi_lib::commands::get_startup_catalog_sync_token,
            yezi_lib::commands::acknowledge_startup_catalog_sync,
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let invoke = |name: &str, args: Value| -> Value {
        get_ipc_response(
            &window,
            tauri::webview::InvokeRequest {
                cmd: name.into(),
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
        .unwrap()
        .deserialize()
        .unwrap()
    };

    let startup = invoke("get_startup_snapshot", json!({}));
    assert_eq!(startup["settings"]["language"], "en-US");
    assert_eq!(startup["favorites"], json!([ids[1]]));
    assert_eq!(startup["cached_updates"], json!([]));
    assert_eq!(startup.get("oauth_user"), Some(&Value::Null));
    assert!(startup.get("startup_catalog_sync_token").is_none());
    assert_eq!(
        invoke("get_startup_catalog_sync_token", json!({})),
        Value::Null
    );
    assert_eq!(
        invoke("acknowledge_startup_catalog_sync", json!({"token": 3})),
        false
    );

    let empty_report = json!({"items":[],"unconfirmed":0,"rate_limited":false});
    assert_eq!(invoke("check_watched_updates", json!({})), empty_report);
    assert_eq!(
        invoke(
            "check_for_updates",
            json!({"forceRefresh":false,"fromInventory":true})
        ),
        empty_report
    );

    let mut input = ids.clone();
    input.extend([
        " STARTUP-FIXTURE/APP-1 ".into(),
        " ".into(),
        "bad-id".into(),
    ]);
    let batch = invoke(
        "get_platforms_lite_batch",
        json!({"ids": input, "forceRefresh": false}),
    );
    let rows = batch.as_array().unwrap();
    assert_eq!(rows.len(), 21);
    for (index, id) in ids.iter().enumerate() {
        assert_eq!(rows[index]["id"], id.as_str());
        assert_eq!(rows[index]["result"]["from_cache"], true);
        assert_eq!(
            rows[index]["result"]["platforms"],
            if index == 0 {
                json!([])
            } else {
                json!(["linux"])
            }
        );
    }
    assert_eq!(
        rows[1]["input_ids"],
        json!([ids[1], "STARTUP-FIXTURE/APP-1"])
    );
    assert_eq!(rows[20]["id"], "bad-id");
    assert!(rows[20]["error"].is_string());
    assert!(rows[20].get("result").is_none());
    assert_eq!(
        invoke("get_platforms_lite_batch", json!({"ids": ["", " "]})),
        json!([])
    );
}
