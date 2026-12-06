//! 强类型领域事件总线：取代原 Tauri 无类型 `emit("yezi://...")` 通道。

use crate::icons::IconReadyPayload;
use crate::models::{DownloadProgressPayload, HostQuotaEvent, UpdateItem, WatchUpdatedPayload};
use serde::Serialize;

/// 更新检查进度事件载荷。
#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckProgress {
    pub checked: usize,
    pub total: usize,
    pub app_id: String,
    pub app_name: String,
}

/// 更新检查完成事件载荷。
#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckFinished {
    pub total_checked: usize,
    pub total_found: usize,
}

/// 核心运行时向 UI 广播的 10 类领域事件。
#[derive(Debug, Clone)]
pub enum CoreEvent {
    QuotaUpdated(HostQuotaEvent),
    WatchUpdated(WatchUpdatedPayload),
    OAuthExpired,
    AffinityUpdated,
    CatalogSynced,
    IconReady(IconReadyPayload),
    DownloadProgress(DownloadProgressPayload),
    UpdateCheckProgress(UpdateCheckProgress),
    UpdateItemFound(UpdateItem),
    UpdateCheckFinished(UpdateCheckFinished),
}

/// 基于 `tokio::sync::broadcast` 的进程内事件总线。
#[derive(Debug, Clone)]
pub struct EventHub {
    tx: tokio::sync::broadcast::Sender<CoreEvent>,
}

impl EventHub {
    pub const DEFAULT_CAPACITY: usize = 512;

    pub fn new(capacity: usize) -> Self {
        let (tx, _) = tokio::sync::broadcast::channel(capacity.max(1));
        Self { tx }
    }

    pub fn emit(&self, event: CoreEvent) {
        let _ = self.tx.send(event);
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<CoreEvent> {
        self.tx.subscribe()
    }
}

impl Default for EventHub {
    fn default() -> Self {
        Self::new(Self::DEFAULT_CAPACITY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_hub_broadcasts_and_delivers_to_subscribers() {
        let hub = EventHub::default();
        let mut rx = hub.subscribe();
        hub.emit(CoreEvent::CatalogSynced);
        let ev = rx.try_recv().expect("subscriber should receive event");
        assert!(matches!(ev, CoreEvent::CatalogSynced));
    }
}
