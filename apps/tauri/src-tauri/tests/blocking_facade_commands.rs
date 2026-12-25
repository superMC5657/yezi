//! Force the blocking pool to stay occupied for one poll. Storage and shell
//! commands must yield to the current-thread executor before doing any work.
use std::{future::Future, sync::Arc, task::Poll};
use tauri::{
    test::{mock_builder, mock_context, noop_assets},
    Manager,
};
use yezi_core::models::InstallPlacement;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};
use yezi_lib::{commands, z_log};

async fn must_yield<F: Future>(mut future: std::pin::Pin<&mut F>) {
    std::future::poll_fn(|cx| {
        assert!(
            future.as_mut().poll(cx).is_pending(),
            "command ran synchronously"
        );
        Poll::Ready(())
    })
    .await;
}

#[test]
fn occupied_worker_pool_keeps_storage_and_file_commands_off_the_dispatcher() {
    let runtime = single_worker_runtime();
    let data = tempfile::tempdir().unwrap();
    runtime.block_on(async {
        let mut opts = BootstrapOptions::new(runtime.handle().clone());
        opts.data_dir = Some(data.path().into());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let core = CoreRuntime::bootstrap(opts).unwrap();
        let asset = yezi_core::models::InstallLocationAsset {
            name: "tool.zip".into(),
            kind: "portable_zip".into(),
            os: "all".into(),
        };
        let expected_preview = core
            .installer()
            .preview_install_dir(
                "acme/tool",
                InstallPlacement::Shared,
                Some("../bad".into()),
                &asset,
            )
            .unwrap_err()
            .to_string();
        let app = mock_builder()
            .manage(core)
            .build(mock_context(noop_assets()))
            .unwrap();
        let state = || app.state::<Arc<CoreRuntime>>();
        let (release, worker) = occupy_blocking_pool().await;

        let settings = commands::get_settings(state());
        let history = commands::uninstall_history_page(state(), 0, 20);
        let preview = commands::preview_install_dir(
            state(),
            "acme/tool".into(),
            Some("shared".into()),
            Some("../bad".into()),
            asset,
        );
        let open = commands::open_folder(state(), String::new());
        let reveal = commands::show_file_in_folder(state(), String::new());
        tokio::pin!(settings, history, preview, open, reveal);
        must_yield(settings.as_mut()).await;
        must_yield(history.as_mut()).await;
        must_yield(preview.as_mut()).await;
        must_yield(open.as_mut()).await;
        must_yield(reveal.as_mut()).await;

        release.send(()).unwrap();
        worker.await.unwrap();
        assert!(settings.await.is_ok());
        assert!(history.await.unwrap().is_empty());
        assert_eq!(preview.await.unwrap_err().to_string(), expected_preview);
        assert_eq!(open.await.unwrap_err().to_string(), "目录路径为空");
        assert_eq!(reveal.await.unwrap_err().to_string(), "文件路径为空");
    });
}

fn log_fixture(
    runtime: &tokio::runtime::Runtime,
) -> (tempfile::TempDir, tauri::App<tauri::test::MockRuntime>) {
    let root = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(runtime.handle().clone());
    opts.data_dir = Some(root.path().join("data"));
    opts.log_dir = Some(root.path().join("logs"));
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    let core = CoreRuntime::bootstrap(opts).unwrap();
    let app = mock_builder()
        .manage(core)
        .invoke_handler(tauri::generate_handler![
            z_log::zlog_get_dir,
            z_log::zlog_export_bundle
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    (root, app)
}

fn single_worker_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap()
}

async fn occupy_blocking_pool() -> (std::sync::mpsc::Sender<()>, tokio::task::JoinHandle<()>) {
    let (release, hold) = std::sync::mpsc::channel();
    let (started, queued) = tokio::sync::oneshot::channel();
    let worker = tokio::task::spawn_blocking(move || {
        started.send(()).unwrap();
        let _ = hold.recv(); // Sender drop on test failure also unblocks the worker.
    });
    queued.await.unwrap();
    (release, worker)
}

#[test]
fn log_get_dir_waits_for_directory_creation_off_the_dispatcher() {
    let runtime = single_worker_runtime();
    runtime.block_on(async {
        let (root, app) = log_fixture(&runtime);
        let dir = root.path().join("logs");
        assert!(!dir.exists());
        let (release, worker) = occupy_blocking_pool().await;
        let lookup = z_log::zlog_get_dir(app.state::<Arc<CoreRuntime>>());
        tokio::pin!(lookup);
        must_yield(lookup.as_mut()).await;
        assert!(!dir.exists(), "directory was created on its first poll");
        release.send(()).unwrap();
        worker.await.unwrap();
        assert_eq!(lookup.await.unwrap(), dir.to_string_lossy());
        assert!(dir.is_dir());
    });
}

#[test]
fn log_export_waits_for_directory_failure_off_the_dispatcher() {
    let runtime = single_worker_runtime();
    runtime.block_on(async {
        let (root, app) = log_fixture(&runtime);
        let dir = root.path().join("logs");
        std::fs::write(&dir, b"file, not a log directory").unwrap();
        let expected = std::fs::create_dir_all(&dir).unwrap_err().to_string();
        let (release, worker) = occupy_blocking_pool().await;
        let export = z_log::zlog_export_bundle(app.state::<Arc<CoreRuntime>>());
        tokio::pin!(export);
        must_yield(export.as_mut()).await;
        release.send(()).unwrap();
        worker.await.unwrap();
        let error = export.await.unwrap_err();
        assert_eq!(error.kind(), yezi_core::AppErrorKind::Io);
        assert_eq!(error.to_string(), expected);
    });
}

#[test]
fn log_commands_keep_path_and_io_error_on_the_mock_ipc_wire() {
    use tauri::test::{get_ipc_response, INVOKE_KEY};
    let runtime = single_worker_runtime();
    let (root, app) = runtime.block_on(async { log_fixture(&runtime) });
    let dir = root.path().join("logs");
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let url = if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    let invoke = |cmd: &str| {
        get_ipc_response(
            &webview,
            tauri::webview::InvokeRequest {
                cmd: cmd.into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: url.parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(serde_json::json!({})),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
    };
    let lookup = || {
        invoke("zlog_get_dir")
            .unwrap()
            .deserialize::<String>()
            .unwrap()
    };
    assert_eq!(lookup(), dir.to_string_lossy());
    assert!(dir.is_dir());

    std::fs::remove_dir(&dir).unwrap();
    let obstruction = b"file, not a log directory";
    std::fs::write(&dir, obstruction).unwrap();
    let expected = std::fs::create_dir_all(&dir).unwrap_err().to_string();
    assert_eq!(lookup(), dir.to_string_lossy());
    let Err(error) = invoke("zlog_export_bundle") else {
        panic!("expected an IPC rejection before opening the dialog");
    };
    assert_eq!(error.as_str(), Some(expected.as_str()));
    assert_eq!(std::fs::read(dir).unwrap(), obstruction);
}
