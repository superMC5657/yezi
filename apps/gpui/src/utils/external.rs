//! 外部链接打开：统一经 `CoreRuntime::system().open_url` 交给系统默认程序。

use crate::app_runtime::YeziGlobal;
use gpui::{App, Task};
use std::sync::Arc;

/// 在后台等待系统启动命令的结果，避免阻塞窗口事件。
pub fn try_open_external_url(url: &str, cx: &App) -> Task<bool> {
    let Some(global) = YeziGlobal::try_global(cx) else {
        return Task::ready(false);
    };
    let core = Arc::clone(&global.core);
    let url = url.to_owned();
    cx.background_executor()
        .spawn(async move { matches!(core.system().open_url(&url), Ok(true)) })
}

pub fn open_external_url(url: &str, cx: &App) {
    try_open_external_url(url, cx).detach();
}

/// 在后台任务中打开外部链接（不阻塞 UI 线程）；运行时未就绪时退化为独立线程直接调用系统打开。
pub fn open_external_url_in_background(url: &str, cx: &App) {
    if YeziGlobal::try_global(cx).is_some() {
        open_external_url(url, cx);
    } else {
        let url_owned = url.to_owned();
        std::thread::spawn(move || {
            let _ = yezi_core::services::system::open_external_url(&url_owned);
        });
    }
}
