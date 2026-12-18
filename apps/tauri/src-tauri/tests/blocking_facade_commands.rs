//! Force the blocking pool to stay occupied for one poll. Storage and shell
//! commands must yield to the current-thread executor before doing any work.
use std::{future::Future, sync::Arc, task::Poll};
use tauri::{
    test::{mock_builder, mock_context, noop_assets},
    Manager,
};
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};
use yezi_lib::commands;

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
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let data = tempfile::tempdir().unwrap();
    runtime.block_on(async {
        let mut opts = BootstrapOptions::new(runtime.handle().clone());
        opts.data_dir = Some(data.path().into());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let core = CoreRuntime::bootstrap(opts).unwrap();
        let expected_preview = core
            .installer()
            .preview_single_file(String::new(), "../bad".into())
            .unwrap_err()
            .to_string();
        let app = mock_builder()
            .manage(core)
            .build(mock_context(noop_assets()))
            .unwrap();
        let state = || app.state::<Arc<CoreRuntime>>();
        let (release, hold) = std::sync::mpsc::channel();
        let (started, queued) = tokio::sync::oneshot::channel();
        let worker = tokio::task::spawn_blocking(move || {
            started.send(()).unwrap();
            // Sender is dropped on assertion failure, so the runtime can still exit.
            let _ = hold.recv();
        });
        queued.await.unwrap();

        let settings = commands::get_settings(state());
        let history = commands::uninstall_history_page(state(), 0, 20);
        let preview = commands::preview_single_file(state(), String::new(), "../bad".into());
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
