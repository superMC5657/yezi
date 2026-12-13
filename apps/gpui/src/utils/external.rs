//! 外部链接打开：统一经 `CoreRuntime::system().open_url` 交给系统默认程序。

use crate::app_runtime::YeziGlobal;
use gpui::App;
use std::sync::Arc;

/// 在当前线程打开外部链接；运行时未就绪或打开失败时静默忽略。
pub fn open_external_url(url: &str, cx: &App) {
    if let Some(global) = YeziGlobal::try_global(cx) {
        let _ = global.core.system().open_url(url);
    }
}

/// 在后台任务中打开外部链接（不阻塞 UI 线程）；运行时未就绪时退化为独立线程直接调用系统打开。
pub fn open_external_url_in_background(url: &str, cx: &App) {
    let url_owned = url.to_string();
    if let Some(global) = YeziGlobal::try_global(cx) {
        let core = Arc::clone(&global.core);
        global.tokio.spawn(async move {
            let _ = core.system().open_url(&url_owned);
        });
    } else {
        std::thread::spawn(move || {
            let _ = yezi_core::services::system::open_external_url(&url_owned);
        });
    }
}
