//! gpui 测试公共工具。

use gpui::{App, TestAppContext};
use std::sync::Arc;
use std::time::{Duration, Instant};
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

const WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(5);

pub(crate) const SELECT_ALL: &str = if cfg!(target_os = "macos") {
    "cmd-a"
} else {
    "ctrl-a"
};

pub(crate) fn make_test_core(
    dir: &std::path::Path,
) -> (Arc<tokio::runtime::Runtime>, Arc<CoreRuntime>) {
    let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
    let mut opts =
        BootstrapOptions::new(tokio.handle().clone()).with_channel(crate::default_gpui_channel());
    opts.data_dir = Some(dir.to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    let core = CoreRuntime::bootstrap_prepared(CoreRuntime::prepare(opts)).unwrap();
    assert_eq!(core.channel, crate::default_gpui_channel());
    use_offline_catalog_fixture(&core);
    (tokio, core)
}

/// Preserve the bundled catalog for UI fixtures without loading live icon URLs
/// during startup preheating. Apply only to a test's own temporary runtime.
pub(crate) fn use_offline_catalog_fixture(core: &yezi_core::runtime::CoreRuntime) {
    let db = core.state.db().unwrap();
    // Replacing the manifest drops source ownership and excludes seed apps
    // from trusted-only operations such as local discovery.
    let sources = db.catalog_app_sources().unwrap();
    db.with_immediate_transaction(|| {
        for mut item in db.list_catalog_apps()? {
            if yezi_core::github::models::CatalogItem::is_remote_http_icon(&item.icon) {
                item.icon.clear();
                let source = sources[&item.id].as_deref().expect("seed source");
                db.upsert_catalog_item_in_tx(&item, source)?;
            }
        }
        db.bump_catalog_projection_revision_in_tx()
    })
    .unwrap();
    core.state.catalog.sync_from_db(&db).unwrap();
}

/// 推进前台执行器并真实等待，直到 `done` 成立；超时则 panic。
///
/// `spawn_core` 的工作跑在真实 tokio 线程上、经 oneshot 回传前台；`run_until_parked`
/// 只排空测试调度器中已就绪的任务，不会等外部线程，单次调用后立即断言会与 tokio 竞态。
#[track_caller]
pub(crate) fn wait_until(cx: &TestAppContext, mut done: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        cx.run_until_parked();
        if cx.read(|cx| done(cx)) {
            return;
        }
        if Instant::now() >= deadline {
            panic!("condition not reached within {WAIT_TIMEOUT:?}");
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}
