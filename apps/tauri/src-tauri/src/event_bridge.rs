//! 领域事件桥接：单点订阅 `yezi-core` 的 [`EventHub`](yezi_core::events::EventHub)，将 10 类强类型
//! [`CoreEvent`] 翻译为 Tauri Web 前端约定的 `yezi://*` 事件名与 JSON 载荷。
//!
//! 滞后（`Lagged`）时换用新接收端，补发被淘汰的信号类事件（[`SignalMarks::missed_since`]），
//! 再经 `CoreRuntime::resync_snapshot` 重推下载、配额与更新缓存的权威状态。
//! 快照读取与图标 `data:` 编码均为同步 IO，在阻塞线程池中执行。

use crate::icon_codec;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast::error::RecvError;
use yezi_core::events::{CoreEvent, SignalMarks};
use yezi_core::icons::IconFetchCtx;
use yezi_core::models::UpdateItem;
use yezi_core::runtime::CoreRuntime;

/// 与 Tauri Web 前端 `src/services/iconStore.ts` 对齐的 `yezi://icon-ready` 事件载荷
/// （`icon` 为远端 URL，前端经 `admitRemoteHit` 按 level 优先级决定是否采纳）。
#[derive(Debug, Clone, Serialize)]
struct TauriIconReadyPayload {
    id: String,
    icon: String,
    level: i32,
    via: String,
    context: IconFetchCtx,
}

/// 在阻塞线程池中编码更新项图标；线程池任务失败时保留原始图标字段。
async fn adapt_update_item_blocking(item: UpdateItem, icons_dir: PathBuf) -> UpdateItem {
    let fallback = item.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut item = item;
        icon_codec::adapt_update_item(&mut item, &icons_dir);
        item
    })
    .await
    .unwrap_or(fallback)
}

/// 将一条核心事件转发为对应的 `yezi://*` Tauri 事件。
async fn forward(handle: &AppHandle, icons_dir: &std::path::Path, event: CoreEvent) {
    match event {
        CoreEvent::QuotaUpdated(ev) => {
            let _ = handle.emit("yezi://quota-updated", ev);
        }
        CoreEvent::WatchUpdated(ev) => {
            let _ = handle.emit("yezi://watch-updated", ev);
        }
        CoreEvent::OAuthExpired => {
            let _ = handle.emit("yezi://oauth-expired", ());
        }
        CoreEvent::AffinityUpdated => {
            let _ = handle.emit("yezi://affinity-updated", ());
        }
        CoreEvent::CatalogSynced => {
            let _ = handle.emit("yezi://catalog-synced", ());
        }
        CoreEvent::IconReady(payload) => {
            let icon = payload.url.trim();
            if !icon.is_empty() {
                let _ = handle.emit(
                    "yezi://icon-ready",
                    TauriIconReadyPayload {
                        id: payload.id,
                        icon: icon.to_string(),
                        level: payload.level,
                        via: payload.via,
                        context: payload.context,
                    },
                );
            }
        }
        CoreEvent::DownloadProgress(payload) => {
            let _ = handle.emit("yezi://download-progress", payload);
        }
        CoreEvent::UpdateCheckProgress(payload) => {
            let _ = handle.emit("yezi://update-check-progress", payload);
        }
        CoreEvent::UpdateItemFound(item) => {
            let item = adapt_update_item_blocking(item, icons_dir.to_path_buf()).await;
            let _ = handle.emit("yezi://update-item-found", item);
        }
        CoreEvent::UpdateCheckFinished(payload) => {
            let _ = handle.emit("yezi://update-check-finished", payload);
        }
    }
}

/// 在阻塞线程池中读取权威快照并编码更新项图标，然后逐项重推。
async fn emit_resync_snapshot(handle: &AppHandle, runtime: &Arc<CoreRuntime>) {
    let runtime = Arc::clone(runtime);
    let snap = tauri::async_runtime::spawn_blocking(move || {
        let mut snap = runtime.resync_snapshot();
        icon_codec::adapt_update_items(&mut snap.cached_updates, &runtime.state.icons_dir());
        snap
    })
    .await;
    let snap = match snap {
        Ok(snap) => snap,
        Err(err) => {
            log::warn!(target: "app", "tauri event bridge resync snapshot failed err={err}");
            return;
        }
    };
    for task in snap.downloads {
        let _ = handle.emit("yezi://download-progress", task.progress);
    }
    for quota in snap.host_quotas {
        let _ = handle.emit("yezi://quota-updated", quota);
    }
    for item in snap.cached_updates {
        let _ = handle.emit("yezi://update-item-found", item);
    }
}

/// 启动后台桥接任务，将 `yezi-core` 广播事件转发到 Tauri WebView。
pub fn spawn(handle: AppHandle, runtime: Arc<CoreRuntime>) {
    let icons_dir = runtime.state.icons_dir();
    let (mut rx, mut seen): (_, SignalMarks) = runtime.events.subscribe_with_marks();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    seen.observe(&event);
                    forward(&handle, &icons_dir, event).await;
                }
                Err(RecvError::Lagged(skipped)) => {
                    log::warn!(
                        target: "app",
                        "tauri event bridge lagged skipped={} events, resyncing snapshot",
                        skipped
                    );
                    let (fresh_rx, current) = runtime.events.subscribe_with_marks();
                    rx = fresh_rx;
                    for event in current.missed_since(&seen) {
                        forward(&handle, &icons_dir, event).await;
                    }
                    seen = current;
                    emit_resync_snapshot(&handle, &runtime).await;
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
}
