//! 强类型领域事件总线：`yezi-core` 后台任务经 [`EventHub`] 向 UI 订阅方广播 [`CoreEvent`]。
//!
//! ## 滞后（Lagged）与快照重建契约
//!
//! [`EventHub`] 基于有界 `tokio::sync::broadcast` 通道（默认容量 [`EventHub::DEFAULT_CAPACITY`] = 512）。
//! 当慢订阅者消费落后超过通道容量时，最旧的未读事件会被淘汰，订阅端下次 `recv()` 将收到
//! [`tokio::sync::broadcast::error::RecvError::Lagged`]。因此 UI 与测试订阅者**不得仅靠事件流维持终态**；
//! 收到 `Lagged` 后必须调用 [`crate::runtime::CoreRuntime::resync_snapshot`] 获取权威
//! [`crate::runtime::RuntimeSnapshot`]（涵盖进行中与已终结下载任务、更新缓存、主机配额及 OAuth 用户快照）
//! 以重建本地状态。

use serde::Serialize;
use yezi_model::icon_meta::IconReadyPayload;
use yezi_model::models::{
    DownloadProgressPayload, HostQuotaEvent, UpdateItem, WatchUpdatedPayload,
};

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

/// 核心运行时向 UI 广播的 10 类强类型领域事件。
#[derive(Debug, Clone)]
pub enum CoreEvent {
    /// 主机速率限制配额已落库更新。
    QuotaUpdated(HostQuotaEvent),
    /// 关注应用发现新版本提醒。
    WatchUpdated(WatchUpdatedPayload),
    /// 检测到 401 鉴权失效且已吊销 OAuth 会话。
    OAuthExpired,
    /// 用户本地/GitHub 亲和度画像或偏好变更。
    AffinityUpdated,
    /// 收录清单同步完成且目录已更新。
    CatalogSynced,
    /// 流式图标补探命中就绪。
    IconReady(IconReadyPayload),
    /// 下载/安装进度与终态变更。
    DownloadProgress(DownloadProgressPayload),
    /// 批量更新检查进度。
    UpdateCheckProgress(UpdateCheckProgress),
    /// 批量更新检查单项发现可更新应用。
    UpdateItemFound(UpdateItem),
    /// 批量更新检查完成汇总。
    UpdateCheckFinished(UpdateCheckFinished),
}

/// 基于 `tokio::sync::broadcast` 的进程内强类型事件总线。
///
/// 无活跃订阅者时 [`EventHub::emit`] 静默丢弃事件。订阅者滞后触发
/// `RecvError::Lagged(n)` 时，须调用 [`crate::runtime::CoreRuntime::resync_snapshot`]
/// 重建权威快照。
#[derive(Debug, Clone)]
pub struct EventHub {
    tx: tokio::sync::broadcast::Sender<CoreEvent>,
}

impl EventHub {
    /// 默认广播队列容量（512 条事件）。
    pub const DEFAULT_CAPACITY: usize = 512;

    /// 创建指定容量（最小钳制为 1）的独立事件总线实例。
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = tokio::sync::broadcast::channel(capacity.max(1));
        Self { tx }
    }

    /// 广播一条领域事件；当前无订阅者时静默丢弃。
    pub fn emit(&self, event: CoreEvent) {
        let _ = self.tx.send(event);
    }

    /// 订阅事件流。订阅者若收到 `RecvError::Lagged(n)`，须调用
    /// [`crate::runtime::CoreRuntime::resync_snapshot`] 重拉完整快照。
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<CoreEvent> {
        self.tx.subscribe()
    }

    /// 测试辅助：订阅并在指定时长内收集到达的事件（跳过中间 `Lagged` 告警计数）。
    #[cfg(any(test, feature = "test-support"))]
    pub async fn collect_for(&self, duration: std::time::Duration) -> Vec<CoreEvent> {
        let mut recorder = EventRecorder::new(self);
        recorder.collect_for(duration).await
    }
}

impl Default for EventHub {
    fn default() -> Self {
        Self::new(Self::DEFAULT_CAPACITY)
    }
}

/// 为 [`DownloadProgressPayload`] 提供向 [`EventHub`] 发射的便捷扩展方法。
pub trait DownloadProgressEventExt {
    fn emit(&self, hub: &EventHub);
}

impl DownloadProgressEventExt for DownloadProgressPayload {
    fn emit(&self, hub: &EventHub) {
        hub.emit(CoreEvent::DownloadProgress(self.clone()));
    }
}

/// 便捷发送单条状态变更进度事件。
pub fn emit_download_state(
    hub: &EventHub,
    task_id: &str,
    state: yezi_model::models::DownloadState,
    message: Option<String>,
    file_name: Option<String>,
) {
    DownloadProgressPayload {
        task_id: task_id.to_string(),
        downloaded_bytes: 0,
        total_bytes: 0,
        speed_bytes_per_sec: 0,
        state,
        message,
        file_name,
    }
    .emit(hub);
}

/// 测试辅助事件记录器：构造即订阅，可非阻塞排空或按窗口收集 [`CoreEvent`]。
#[cfg(any(test, feature = "test-support"))]
pub struct EventRecorder {
    rx: tokio::sync::broadcast::Receiver<CoreEvent>,
    lagged: u64,
}

#[cfg(any(test, feature = "test-support"))]
impl EventRecorder {
    /// 从给定 [`EventHub`] 立即建立订阅并返回记录器。
    pub fn new(hub: &EventHub) -> Self {
        Self {
            rx: hub.subscribe(),
            lagged: 0,
        }
    }

    /// 累计被 `broadcast` 淘汰的滞后事件总数。
    pub fn lagged_count(&self) -> u64 {
        self.lagged
    }

    /// 非阻塞读取当前队列中所有已到达事件。
    pub fn drain(&mut self) -> Vec<CoreEvent> {
        use tokio::sync::broadcast::error::TryRecvError;
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(ev) => out.push(ev),
                Err(TryRecvError::Lagged(n)) => {
                    self.lagged = self.lagged.saturating_add(n);
                }
                Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            }
        }
        out
    }

    /// 在给定超时内等待下一条事件（跳过 `Lagged` 错误）。
    pub async fn recv_timeout(&mut self, duration: std::time::Duration) -> Option<CoreEvent> {
        use tokio::sync::broadcast::error::RecvError;
        let deadline = tokio::time::Instant::now() + duration;
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return None;
            }
            let remaining = deadline - now;
            match tokio::time::timeout(remaining, self.rx.recv()).await {
                Ok(Ok(ev)) => return Some(ev),
                Ok(Err(RecvError::Lagged(n))) => {
                    self.lagged = self.lagged.saturating_add(n);
                }
                Ok(Err(RecvError::Closed)) | Err(_) => return None,
            }
        }
    }

    /// 在指定时长内持续收集全部事件并返回（先排空已有事件）。
    pub async fn collect_for(&mut self, duration: std::time::Duration) -> Vec<CoreEvent> {
        let mut out = self.drain();
        let deadline = tokio::time::Instant::now() + duration;
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                break;
            }
            match self.recv_timeout(deadline - now).await {
                Some(ev) => out.push(ev),
                None => break,
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use yezi_model::icon_meta::{IconFetchCtx, IconReadyPayload};
    use yezi_model::models::{
        DownloadProgressPayload, HostQuotaEvent, UpdateItem, WatchUpdatedPayload,
    };

    fn sample_events_all_10() -> Vec<CoreEvent> {
        vec![
            CoreEvent::QuotaUpdated(HostQuotaEvent {
                host: "github.com".to_string(),
                rate_limit_remaining: Some(4999),
                rate_limit_limit: Some(5000),
                rate_limit_reset: Some(1_700_000_000),
            }),
            CoreEvent::WatchUpdated(WatchUpdatedPayload {
                app_id: "acme/tool".to_string(),
                version: "v1.2.0".to_string(),
            }),
            CoreEvent::OAuthExpired,
            CoreEvent::AffinityUpdated,
            CoreEvent::CatalogSynced,
            CoreEvent::IconReady(IconReadyPayload {
                id: "acme/tool".to_string(),
                path: std::path::PathBuf::from("/tmp/icons/tool.png"),
                level: 2,
                via: "live".to_string(),
                context: IconFetchCtx::Search {
                    search_id: "s1".to_string(),
                    gen: 1,
                },
            }),
            CoreEvent::DownloadProgress(DownloadProgressPayload {
                task_id: "acme/tool".to_string(),
                downloaded_bytes: 512,
                total_bytes: 1024,
                speed_bytes_per_sec: 512,
                state: crate::models::DownloadState::Downloading,
                message: None,
                file_name: Some("tool.exe".to_string()),
            }),
            CoreEvent::UpdateCheckProgress(UpdateCheckProgress {
                checked: 1,
                total: 2,
                app_id: "acme/tool".to_string(),
                app_name: "Tool".to_string(),
            }),
            CoreEvent::UpdateItemFound(UpdateItem {
                app_id: "acme/tool".to_string(),
                app_name: "Tool".to_string(),
                current_version: "v1.0.0".to_string(),
                latest_version: "v1.2.0".to_string(),
                changelog: "notes".to_string(),
                icon: None,
                icon_bg: None,
            }),
            CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
                total_checked: 2,
                total_found: 1,
            }),
        ]
    }

    fn event_discriminant_name(ev: &CoreEvent) -> &'static str {
        match ev {
            CoreEvent::QuotaUpdated(_) => "QuotaUpdated",
            CoreEvent::WatchUpdated(_) => "WatchUpdated",
            CoreEvent::OAuthExpired => "OAuthExpired",
            CoreEvent::AffinityUpdated => "AffinityUpdated",
            CoreEvent::CatalogSynced => "CatalogSynced",
            CoreEvent::IconReady(_) => "IconReady",
            CoreEvent::DownloadProgress(_) => "DownloadProgress",
            CoreEvent::UpdateCheckProgress(_) => "UpdateCheckProgress",
            CoreEvent::UpdateItemFound(_) => "UpdateItemFound",
            CoreEvent::UpdateCheckFinished(_) => "UpdateCheckFinished",
        }
    }

    #[test]
    fn emit_without_subscribers_silently_drops() {
        let hub = EventHub::default();
        for ev in sample_events_all_10() {
            hub.emit(ev);
        }
        let mut rec = EventRecorder::new(&hub);
        assert!(rec.drain().is_empty());
    }

    #[test]
    fn event_hub_delivers_all_10_variants_to_multiple_subscribers() {
        let hub = EventHub::default();
        let mut r1 = EventRecorder::new(&hub);
        let mut r2 = EventRecorder::new(&hub);

        let sent = sample_events_all_10();
        assert_eq!(sent.len(), 10);
        for ev in sent {
            hub.emit(ev);
        }

        let got1: Vec<&'static str> = r1.drain().iter().map(event_discriminant_name).collect();
        let got2: Vec<&'static str> = r2.drain().iter().map(event_discriminant_name).collect();
        let expected = vec![
            "QuotaUpdated",
            "WatchUpdated",
            "OAuthExpired",
            "AffinityUpdated",
            "CatalogSynced",
            "IconReady",
            "DownloadProgress",
            "UpdateCheckProgress",
            "UpdateItemFound",
            "UpdateCheckFinished",
        ];
        assert_eq!(got1, expected);
        assert_eq!(got2, expected);
    }

    #[tokio::test]
    async fn event_hub_collect_for_and_recorder_capture_async_events() {
        let hub = EventHub::default();
        let hub_bg = hub.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            hub_bg.emit(CoreEvent::CatalogSynced);
            hub_bg.emit(CoreEvent::AffinityUpdated);
        });
        let collected = hub.collect_for(Duration::from_millis(60)).await;
        assert_eq!(collected.len(), 2);
        assert!(matches!(collected[0], CoreEvent::CatalogSynced));
        assert!(matches!(collected[1], CoreEvent::AffinityUpdated));
    }
}
