#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

#[path = "../../../../tests/fixtures/installer_shell.rs"]
mod fixture;

#[test]
fn manual_archive_returns_the_real_ipc_rejection_without_fetch_or_registration() {
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use yezi_core::runtime::{BootstrapOptions, CoreRuntime};
    let dir = tempfile::tempdir().unwrap();
    let downloads = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut opts = BootstrapOptions::new(runtime.handle().clone());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    opts.data_dir = Some(dir.path().into());
    {
        let first = runtime.block_on(async { CoreRuntime::bootstrap(opts.clone()).unwrap() });
        fixture::seed_pending(&first);
    }
    let core = runtime.block_on(async { CoreRuntime::bootstrap(opts).unwrap() });
    let listener = fixture::seed(&core, downloads.path());
    let app = mock_builder()
        .manage(core.clone())
        .invoke_handler(tauri::generate_handler![
            yezi_lib::commands::install_app,
            yezi_lib::commands::get_installed_apps,
            yezi_lib::commands::uninstall_history_page
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let read = |cmd: &str, args| {
        get_ipc_response(
            &webview,
            tauri::webview::InvokeRequest {
                cmd: cmd.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(args),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
        .expect("read-only command")
    };
    for _ in 0..2 {
        let installed = read("get_installed_apps", serde_json::json!({}))
            .deserialize::<Vec<yezi_core::models::InstalledApp>>()
            .unwrap();
        assert!(!installed.iter().any(|r| r.app_id.starts_with("fixture/")));
        let rows = read(
            "uninstall_history_page",
            serde_json::json!({"offset":0,"count":25}),
        )
        .deserialize::<Vec<yezi_core::services::UninstallHistory>>()
        .unwrap();
        fixture::assert_pending(&rows);
        assert!(core.installer().downloads_snapshot().is_empty());
    }
    let response = get_ipc_response(
        &webview,
        tauri::webview::InvokeRequest {
            cmd: "install_app".into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
            body: tauri::ipc::InvokeBody::Json(
                serde_json::json!({"appId": fixture::APP, "assetName":fixture::ASSET, "attemptId":48}),
            ),
        },
    );
    let Err(value) = response else {
        panic!("expected an IPC rejection");
    };
    fixture::assert_rejection(value.as_str().unwrap(), &listener, downloads.path());
    assert!(core
        .state
        .db()
        .unwrap()
        .get_installed_app(fixture::APP)
        .unwrap()
        .is_none());
}

#[path = "../../../../tests/fixtures/portable_shell.rs"]
mod portable;

#[test]
fn linux_portable_ipc_reopens_installs_updates_and_uninstalls() {
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    use yezi_core::{
        models::InstalledApp,
        runtime::{BootstrapOptions, CoreRuntime},
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bin");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("settings.json"), b"user prefs").unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut opts = BootstrapOptions::new(runtime.handle().clone());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    opts.data_dir = Some(dir.path().into());
    for (i, version) in ["1.0.0", "2.0.0"].into_iter().enumerate() {
        let core = runtime.block_on(async { CoreRuntime::bootstrap(opts.clone()).unwrap() });
        let server = portable::publish(&core, dir.path(), version);
        let app = mock_builder()
            .manage(core.clone())
            .invoke_handler(tauri::generate_handler![
                yezi_lib::commands::get_installed_apps,
                yezi_lib::commands::install_app,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let invoke = |cmd: &str, json| {
            get_ipc_response(
                &webview,
                tauri::webview::InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: "tauri://localhost".parse().unwrap(),
                    body: tauri::ipc::InvokeBody::Json(json),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
            )
            .unwrap_or_else(|e| panic!("{cmd}: {e:?}"))
        };
        let read = || {
            invoke("get_installed_apps", serde_json::json!({}))
                .deserialize::<Vec<InstalledApp>>()
                .unwrap()
                .into_iter()
                .find(|a| a.app_id == portable::APP)
        };
        assert_eq!(read().map(|r| r.version), (i > 0).then(|| "1.0.0".into()));
        let saved = invoke(
            "install_app",
            serde_json::json!({"appId":portable::APP,"assetName":portable::ASSET,
                "mode":if i==0{"install"}else{"update"},
                "customInstallDir":(i==0).then_some(&path), "placement":(i==0).then_some("shared"),
                "attemptId":100+i
            }),
        )
        .deserialize::<InstalledApp>()
        .unwrap();
        assert_eq!(saved.version, version);
        assert_eq!(
            read().unwrap().install_path,
            path.join(portable::INSTALLED).to_str().unwrap()
        );
        assert!(core
            .installer()
            .downloads_snapshot()
            .iter()
            .any(|row| row.task_id == portable::APP
                && row.state == yezi_core::models::DownloadState::Verified));
        portable::version_at(&path, version);
        server.join().unwrap();
    }
    let core = runtime.block_on(async { CoreRuntime::bootstrap(opts).unwrap() });
    runtime.block_on(portable::uninstall_without_backup(&core, &path));
}
