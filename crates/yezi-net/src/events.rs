//! 强类型领域事件总线：`yezi-core` 后台任务经 [`EventHub`] 向 UI 订阅方广播 [`CoreEvent`]。
//!
//! ## 滞后（Lagged）与快照重建契约
//!
//! [`EventHub`] 基于有界 `tokio::sync::broadcast` 通道（默认容量 [`EventHub::DEFAULT_CAPACITY`] = 512）。
//! 订阅者落后超过容量时，最旧的未读事件会被淘汰。两端通过 `yezi-core` 的
//! `CoreEventStream` 处理 `Lagged`，统一切换订阅、重建快照并交付保留帧（ADR-0041）。
//!
//! 快照无法表达「发生过一次」的信号类事件（`OAuthExpired` / `AffinityUpdated` /
//! `CatalogSynced` / `UpdateCheckFinished`）。[`EventHub`] 因此为它们维护单调代数账本
//! [`SignalMarks`]。首次订阅用 [`EventHub::subscribe_with_marks`] 取得与接收端起点一致的账本。
//! 滞后时 [`EventFence::cut`] 同时切换接收端、保留未读帧并取得账本，
//! [`SignalMarks::missed_since`] 用于补发未见信号（每类折叠为最近一次）。

use serde::Serialize;
use std::sync::{Arc, Mutex, MutexGuard};
use yezi_model::icon_meta::IconReadyPayload;
use yezi_model::models::{
    DownloadProgressPayload, HostQuotaEvent, SharedUpdateItem, WatchUpdatedPayload,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateCheckFinished {
    pub total_checked: usize,
    pub total_found: usize,
}

/// 核心运行时向 UI 广播的 强类型领域事件。
#[derive(Debug, Clone)]
pub enum CoreEvent {
    /// 只发布插件服务已提交的修订号，正文与结果仅由发起请求接收。
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    PluginsChanged(u64),
    /// 主机配额已接受并立即可见；后台按批持久化。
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
    /// 广播时共享更新日志和发布凭据，避免每个订阅者深拷贝资产映射。
    UpdateItemFound(SharedUpdateItem),
    /// 批量更新检查完成汇总。
    UpdateCheckFinished(UpdateCheckFinished),
}

/// 信号类事件的单调代数账本：每类记录累计广播次数，`UpdateCheckFinished` 另存最近一次载荷。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignalMarks {
    oauth_expired: u64,
    affinity_updated: u64,
    catalog_synced: u64,
    update_check_finished: u64,
    last_update_check: Option<UpdateCheckFinished>,
}

impl SignalMarks {
    /// 记入一条已收到（或已广播）的事件；非信号类事件忽略。
    pub fn observe(&mut self, event: &CoreEvent) {
        match event {
            CoreEvent::OAuthExpired => self.oauth_expired += 1,
            CoreEvent::AffinityUpdated => self.affinity_updated += 1,
            CoreEvent::CatalogSynced => self.catalog_synced += 1,
            CoreEvent::UpdateCheckFinished(payload) => {
                self.update_check_finished += 1;
                self.last_update_check = Some(payload.clone());
            }
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            CoreEvent::PluginsChanged(_) => {}
            CoreEvent::QuotaUpdated(_)
            | CoreEvent::WatchUpdated(_)
            | CoreEvent::IconReady(_)
            | CoreEvent::DownloadProgress(_)
            | CoreEvent::UpdateCheckProgress(_)
            | CoreEvent::UpdateItemFound(_) => {}
        }
    }

    /// 相对订阅端已见账本 `seen` 推进过的信号事件，每类折叠为最近一次。
    pub fn missed_since(&self, seen: &SignalMarks) -> Vec<CoreEvent> {
        let mut missed = Vec::new();
        if self.oauth_expired > seen.oauth_expired {
            missed.push(CoreEvent::OAuthExpired);
        }
        if self.affinity_updated > seen.affinity_updated {
            missed.push(CoreEvent::AffinityUpdated);
        }
        if self.catalog_synced > seen.catalog_synced {
            missed.push(CoreEvent::CatalogSynced);
        }
        if self.update_check_finished > seen.update_check_finished {
            if let Some(payload) = &self.last_update_check {
                missed.push(CoreEvent::UpdateCheckFinished(payload.clone()));
            }
        }
        missed
    }
}

/// 基于 `tokio::sync::broadcast` 的进程内强类型事件总线。
///
/// 无活跃订阅者时 [`EventHub::emit`] 只更新信号账本。两端通过 `CoreEventStream`
/// 订阅，滞后时由它调用 [`EventFence::cut`] 并依次交付快照、未见信号与保留帧。
#[derive(Debug, Clone)]
pub struct EventHub {
    tx: tokio::sync::broadcast::Sender<CoreEvent>,
    /// 与 `tx.send` / `tx.subscribe` 同锁更新，使订阅起点与账本严格对齐。
    marks: Arc<Mutex<SignalMarks>>,
}

pub struct EventFence(Arc<Mutex<SignalMarks>>);

impl EventFence {
    /// Capture the remaining buffer and a new receiver at the same publication boundary.
    pub fn cut(
        &self,
        rx: &mut tokio::sync::broadcast::Receiver<CoreEvent>,
    ) -> (SignalMarks, Vec<CoreEvent>) {
        use tokio::sync::broadcast::error::TryRecvError;
        let marks = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = rx.resubscribe();
        let mut pending = Vec::new();
        loop {
            match rx.try_recv() {
                Ok(event) => pending.push(event),
                Err(TryRecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
        *rx = fresh;
        (marks.clone(), pending)
    }
}

impl EventHub {
    pub fn fence(&self) -> EventFence {
        EventFence(self.marks.clone())
    }

    /// 默认广播队列容量（512 条事件）。
    pub const DEFAULT_CAPACITY: usize = 512;

    /// 创建指定容量（最小钳制为 1）的独立事件总线实例。
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = tokio::sync::broadcast::channel(capacity.max(1));
        Self {
            tx,
            marks: Arc::default(),
        }
    }

    fn lock_marks(&self) -> MutexGuard<'_, SignalMarks> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 广播一条领域事件；当前无订阅者时静默丢弃（信号类事件仍记入账本）。
    pub fn emit(&self, event: CoreEvent) {
        let mut marks = self.lock_marks();
        marks.observe(&event);
        let _ = self.tx.send(event);
    }

    /// 订阅事件流并返回订阅起点的信号账本：之后收到的每条事件都晚于该账本。
    /// 滞后时由 [`EventFence::cut`] 切换订阅并保留仍在缓冲区中的帧。
    pub fn subscribe_with_marks(
        &self,
    ) -> (tokio::sync::broadcast::Receiver<CoreEvent>, SignalMarks) {
        let marks = self.lock_marks();
        (self.tx.subscribe(), marks.clone())
    }

    /// 订阅事件流。订阅者若收到 `RecvError::Lagged(n)`，须调用
    /// `CoreRuntime::resync_snapshot` 重拉完整快照。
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
    fn emit(self, hub: &EventHub);
}

impl DownloadProgressEventExt for DownloadProgressPayload {
    fn emit(self, hub: &EventHub) {
        hub.emit(CoreEvent::DownloadProgress(self));
    }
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

    fn sample_events() -> Vec<CoreEvent> {
        vec![
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            CoreEvent::PluginsChanged(42),
            CoreEvent::QuotaUpdated(HostQuotaEvent {
                resource: Default::default(),
                host: "github.com".to_string(),
                rate_limit_remaining: Some(4999),
                rate_limit_limit: Some(5000),
                revision: 0,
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
                url: "https://cdn.simpleicons.org/tool".to_string(),
                level: 2,
                via: "live".to_string(),
                context: IconFetchCtx::Search {
                    search_id: "s1".to_string(),
                    gen: 1,
                },
            }),
            CoreEvent::DownloadProgress(DownloadProgressPayload {
                attempt_id: None,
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
            CoreEvent::UpdateItemFound(Arc::new(UpdateItem {
                release_target: None,
                app_id: "acme/tool".to_string(),
                app_name: "Tool".to_string(),
                current_version: "v1.0.0".to_string(),
                latest_version: "v1.2.0".to_string(),
                changelog: "notes".to_string(),
                icon: None,
                icon_bg: None,
            })),
            CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
                total_checked: 2,
                total_found: 1,
            }),
        ]
    }

    fn event_discriminant_name(ev: &CoreEvent) -> &'static str {
        match ev {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            CoreEvent::PluginsChanged(_) => "PluginsChanged",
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
    fn update_subscribers_share_the_same_payload() {
        let hub = EventHub::new(2);
        let mut first = hub.subscribe();
        let mut second = hub.subscribe();
        let event = sample_events()
            .into_iter()
            .find(|e| matches!(e, CoreEvent::UpdateItemFound(_)))
            .unwrap();
        hub.emit(event);
        let (CoreEvent::UpdateItemFound(a), CoreEvent::UpdateItemFound(b)) =
            (first.try_recv().unwrap(), second.try_recv().unwrap())
        else {
            panic!("both subscribers should receive the update");
        };
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn subscribe_with_marks_replays_only_signals_evicted_by_lag() {
        let hub = EventHub::new(2);
        let mut recorder = EventRecorder::new(&hub);
        let (mut rx, mut seen) = hub.subscribe_with_marks();
        assert_eq!(seen, SignalMarks::default());

        hub.emit(CoreEvent::OAuthExpired);
        hub.emit(CoreEvent::CatalogSynced);
        hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: 3,
            total_found: 1,
        }));
        hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
            total_checked: 4,
            total_found: 2,
        }));
        hub.emit(CoreEvent::AffinityUpdated);

        assert!(matches!(
            rx.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(3))
        ));
        assert_eq!(recorder.drain().len(), 2);
        assert_eq!(recorder.lagged_count(), 3);
        // 滞后点之后仍在缓冲中的事件由新接收端起点之前的账本覆盖，旧接收端直接丢弃。
        let (mut fresh_rx, current) = hub.subscribe_with_marks();
        let names: Vec<&str> = current
            .missed_since(&seen)
            .iter()
            .map(event_discriminant_name)
            .collect();
        assert_eq!(
            names,
            vec![
                "OAuthExpired",
                "AffinityUpdated",
                "CatalogSynced",
                "UpdateCheckFinished"
            ]
        );
        match current.missed_since(&seen).pop() {
            Some(CoreEvent::UpdateCheckFinished(p)) => {
                assert_eq!((p.total_checked, p.total_found), (4, 2));
            }
            other => panic!("expected latest UpdateCheckFinished, got {other:?}"),
        }
        seen = current;
        assert!(hub.subscribe_with_marks().1.missed_since(&seen).is_empty());

        hub.emit(CoreEvent::CatalogSynced);
        let ev = fresh_rx.try_recv().expect("fresh receiver gets new events");
        seen.observe(&ev);
        assert!(hub.subscribe_with_marks().1.missed_since(&seen).is_empty());
    }

    #[test]
    fn emit_without_subscribers_silently_drops() {
        let hub = EventHub::default();
        for ev in sample_events() {
            hub.emit(ev);
        }
        let mut rec = EventRecorder::new(&hub);
        assert!(rec.drain().is_empty());
    }

    #[test]
    fn event_hub_delivers_all_variants_to_multiple_subscribers() {
        let hub = EventHub::default();
        let mut r1 = EventRecorder::new(&hub);
        let mut r2 = EventRecorder::new(&hub);

        let sent = sample_events();
        assert_eq!(sent.len(), 11);
        for ev in sent {
            hub.emit(ev);
        }

        let got1: Vec<&'static str> = r1.drain().iter().map(event_discriminant_name).collect();
        let got2: Vec<&'static str> = r2.drain().iter().map(event_discriminant_name).collect();
        let expected = vec![
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            "PluginsChanged",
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
        assert_eq!((r1.lagged_count(), r2.lagged_count()), (0, 0));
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
