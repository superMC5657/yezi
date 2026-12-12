//! 领域事件桥接：单点订阅 `yezi-core` 的 [`EventHub`]，将 10 类强类型 [`CoreEvent`]
//! 翻译为 Tauri Web 前端约定的 `yezi://*` 事件名与 JSON 载荷，并在滞后时经
//! `CoreRuntime::resync_snapshot` 重同步权威状态。

use crate::icon_codec;
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast::error::RecvError;
use yezi_core::events::CoreEvent;
use yezi_core::icons::IconFetchCtx;
use yezi_core::models::DownloadProgressPayload;
use yezi_core::runtime::CoreRuntime;

/// 与 Tauri Web 前端 `src/services/iconStore.ts` 对齐的 `yezi://icon-ready` 事件载荷
/// （`icon` 沿用 `main` 基线远端 URL 契约，以走 `admitRemoteHit` 推进 level 优先判定）。
#[derive(Debug, Clone, Serialize)]
struct TauriIconReadyPayload {
    id: String,
    icon: String,
    level: i32,
    via: String,
    context: IconFetchCtx,
}

fn emit_resync_snapshot(handle: &AppHandle, runtime: &CoreRuntime) {
    let snap = runtime.resync_snapshot();
    let icons_dir = runtime.state.icons_dir();
    for task in snap.downloads {
        let payload = DownloadProgressPayload {
            task_id: task.task_id,
            downloaded_bytes: task.downloaded_bytes,
            total_bytes: task.total_bytes,
            speed_bytes_per_sec: task.speed_bytes_per_sec,
            state: task.state,
            message: task.message,
            file_name: task.file_name,
        };
        let _ = handle.emit("yezi://download-progress", payload);
    }
    for quota in snap.host_quotas {
        let _ = handle.emit("yezi://quota-updated", quota);
    }
    for mut item in snap.cached_updates {
        icon_codec::adapt_update_item(&mut item, &icons_dir);
        let _ = handle.emit("yezi://update-item-found", item);
    }
}

/// 启动后台桥接任务，将 `yezi-core` 广播事件转发到 Tauri WebView。
pub fn spawn(
    handle: AppHandle,
    runtime: Arc<CoreRuntime>,
    mut rx: tokio::sync::broadcast::Receiver<CoreEvent>,
) {
    let icons_dir = runtime.state.icons_dir();
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(CoreEvent::QuotaUpdated(ev)) => {
                    let _ = handle.emit("yezi://quota-updated", ev);
                }
                Ok(CoreEvent::WatchUpdated(ev)) => {
                    let _ = handle.emit("yezi://watch-updated", ev);
                }
                Ok(CoreEvent::OAuthExpired) => {
                    let _ = handle.emit("yezi://oauth-expired", ());
                }
                Ok(CoreEvent::AffinityUpdated) => {
                    let _ = handle.emit("yezi://affinity-updated", ());
                }
                Ok(CoreEvent::CatalogSynced) => {
                    let _ = handle.emit("yezi://catalog-synced", ());
                }
                Ok(CoreEvent::IconReady(payload)) => {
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
                Ok(CoreEvent::DownloadProgress(payload)) => {
                    let _ = handle.emit("yezi://download-progress", payload);
                }
                Ok(CoreEvent::UpdateCheckProgress(payload)) => {
                    let _ = handle.emit("yezi://update-check-progress", payload);
                }
                Ok(CoreEvent::UpdateItemFound(mut item)) => {
                    icon_codec::adapt_update_item(&mut item, &icons_dir);
                    let _ = handle.emit("yezi://update-item-found", item);
                }
                Ok(CoreEvent::UpdateCheckFinished(payload)) => {
                    let _ = handle.emit("yezi://update-check-finished", payload);
                }
                Err(RecvError::Lagged(skipped)) => {
                    log::warn!(
                        target: "app",
                        "tauri event bridge lagged skipped={} events, resyncing snapshot",
                        skipped
                    );
                    emit_resync_snapshot(&handle, &runtime);
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
}
