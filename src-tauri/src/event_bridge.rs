//! 领域事件桥接：单点订阅 `yezi-core` 的 [`EventHub`]，将 10 类强类型 [`CoreEvent`]
//! 翻译为 Tauri Web 前端约定的 `yezi://*` 事件名与 JSON 载荷。

use crate::icon_codec;
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast::error::RecvError;
use yezi_core::events::CoreEvent;
use yezi_core::icons::IconFetchCtx;

/// 与 Tauri Web 前端 `src/services/iconStore.ts` 对齐的 `yezi://icon-ready` 事件载荷。
#[derive(Debug, Clone, Serialize)]
struct TauriIconReadyPayload {
    id: String,
    icon: String,
    level: i32,
    via: String,
    context: IconFetchCtx,
}

/// 启动后台桥接任务，将 `yezi-core` 广播事件转发到 Tauri WebView。
pub fn spawn(handle: AppHandle, mut rx: tokio::sync::broadcast::Receiver<CoreEvent>) {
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
                    let path = payload.path;
                    let data_uri = tokio::task::spawn_blocking(move || {
                        yezi_core::icons::path_to_data_uri(&path)
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(icon) = data_uri {
                        let _ = handle.emit(
                            "yezi://icon-ready",
                            TauriIconReadyPayload {
                                id: payload.id,
                                icon,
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
                    icon_codec::adapt_update_item(&mut item);
                    let _ = handle.emit("yezi://update-item-found", item);
                }
                Ok(CoreEvent::UpdateCheckFinished(payload)) => {
                    let _ = handle.emit("yezi://update-check-finished", payload);
                }
                Err(RecvError::Lagged(skipped)) => {
                    log::warn!(
                        target: "app",
                        "tauri event bridge lagged skipped={} events",
                        skipped
                    );
                }
                Err(RecvError::Closed) => break,
            }
        }
    });
}
