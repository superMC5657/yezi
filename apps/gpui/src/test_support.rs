//! gpui 测试公共工具。

use gpui::{App, TestAppContext};
use std::time::{Duration, Instant};

const WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(5);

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
