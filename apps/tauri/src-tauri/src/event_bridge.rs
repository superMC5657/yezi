//! Translate the shared recovery stream into backwards-compatible WebView events.
use crate::icon_codec;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use yezi_core::event_stream::{BridgedEvent, CoreEventStream};
use yezi_core::events::CoreEvent;
use yezi_core::icons::IconFetchCtx;
use yezi_core::models::UpdateItem;
use yezi_core::runtime::{CoreRuntime, RuntimeSnapshot};

/// 与 Tauri Web 前端 `src/services/iconStore.ts` 对齐的 `yezi://icon-ready` 事件载荷
/// （`icon` 为远端 URL，前端经 `admitIconHit` 按 level 优先级决定是否采纳）。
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

#[derive(Clone, Serialize)]
struct ResyncPayload {
    pending: bool,
    generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    oauth_user: Option<Option<yezi_core::oauth::OAuthUser>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cached_updates: Option<Vec<UpdateItem>>,
}

async fn emit_resync_snapshot(
    handle: &AppHandle,
    icons_dir: &std::path::Path,
    snap: RuntimeSnapshot,
) {
    let cached_updates = match snap.cached_updates {
        Some(rows) if !rows.is_empty() => {
            let fallback = rows.clone();
            let dir = icons_dir.to_owned();
            Some(
                tauri::async_runtime::spawn_blocking(move || {
                    let mut rows = rows;
                    icon_codec::adapt_update_items(&mut rows, &dir);
                    rows
                })
                .await
                .unwrap_or(fallback),
            )
        }
        other => other,
    };
    for task in snap.downloads {
        let _ = handle.emit("yezi://download-progress", task.progress);
    }
    for quota in snap.host_quotas.into_iter().flatten() {
        let _ = handle.emit("yezi://quota-updated", quota);
    }
    for row in cached_updates.iter().flatten() {
        #[derive(Clone, Serialize)]
        struct ReplayItem<'a> {
            #[serde(flatten)]
            item: &'a UpdateItem,
            resync_generation: u64,
        }
        let _ = handle.emit(
            "yezi://update-item-found",
            ReplayItem {
                item: row,
                resync_generation: snap.generation,
            },
        );
    }
    let _ = handle.emit(
        "yezi://resync-snapshot",
        ResyncPayload {
            pending: false,
            generation: snap.generation,
            oauth_user: snap.oauth_user,
            cached_updates,
        },
    );
}

pub fn spawn(handle: AppHandle, runtime: Arc<CoreRuntime>) {
    let icons_dir = runtime.state.icons_dir();
    let mut stream = CoreEventStream::new(runtime);
    tauri::async_runtime::spawn(async move {
        let mut retained = 0;
        let mut restored = std::collections::HashSet::new();
        while let Some(message) = stream
            .next(|generation| {
                let _ = handle.emit(
                    "yezi://resync-snapshot",
                    ResyncPayload {
                        pending: true,
                        generation,
                        oauth_user: None,
                        cached_updates: None,
                    },
                );
            })
            .await
        {
            match message {
                BridgedEvent::Event(event) => {
                    if retained > 0 {
                        retained -= 1;
                        if matches!(&event, CoreEvent::DownloadProgress(p) if restored.contains(
                            &yezi_core::forge::canonical_lookup_id(&p.task_id)))
                        {
                            continue;
                        }
                    }
                    forward(&handle, &icons_dir, event).await;
                }
                BridgedEvent::Resync {
                    skipped,
                    snapshot,
                    missed_signals,
                } => {
                    log::warn!(target: "app", "event bridge lagged skipped={skipped}");
                    retained = stream.retained_len();
                    restored = snapshot
                        .downloads
                        .iter()
                        .map(|d| d.task_id.clone())
                        .collect();
                    emit_resync_snapshot(&handle, &icons_dir, snapshot).await;
                    for ev in missed_signals {
                        if matches!(ev, CoreEvent::OAuthExpired) {
                            let _ =
                                handle.emit("yezi://oauth-expired", Recovered { recovered: true });
                        } else {
                            forward(&handle, &icons_dir, ev).await;
                        }
                    }
                }
            }
        }
    });
}

#[derive(Clone, Serialize)]
struct Recovered {
    recovered: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_snapshot_preserves_unknown_versus_confirmed_empty() {
        let unknown = ResyncPayload {
            pending: false,
            generation: 2,
            oauth_user: None,
            cached_updates: None,
        };
        let value = serde_json::to_value(&unknown).unwrap();
        assert!(value.get("oauth_user").is_none());
        assert!(value.get("cached_updates").is_none());
        let empty = ResyncPayload {
            oauth_user: Some(None),
            cached_updates: Some(Vec::new()),
            ..unknown
        };
        assert_eq!(
            serde_json::to_value(empty).unwrap(),
            serde_json::json!({
                "pending": false, "generation": 2, "oauth_user": null, "cached_updates": []
            })
        );
    }
}
