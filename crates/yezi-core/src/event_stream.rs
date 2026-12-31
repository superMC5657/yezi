//! A marked subscription shared by all clients. All snapshot IO runs on the
//! runtime that owns the database, never the UI executor polling this stream.
use crate::events::{CoreEvent, EventFence, EventHub, SignalMarks};
use crate::runtime::{CoreRuntime, RuntimeSnapshot};
#[cfg(yezi_desktop)]
use std::collections::HashSet;
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::broadcast::{
    error::{RecvError, TryRecvError},
    Receiver,
};

/// Only pre-cut download frames can be covered. Their metadata can still
/// fill gaps, but their state must not overwrite the recovered task.
pub struct StreamEvent {
    pub event: CoreEvent,
    pub covered_by_snapshot: bool,
}

pub enum BridgedEvent {
    Event(StreamEvent),
    Resync {
        skipped: u64,
        snapshot: RuntimeSnapshot,
        missed_signals: Vec<CoreEvent>,
    },
}

// A cut consumes the old receiver. Keep the pending read and its frames on
// the stream so that dropping a next() future cannot abandon the cut.
struct PendingRecovery {
    skipped: u64,
    backlog: Vec<CoreEvent>,
    missed_signals: Vec<CoreEvent>,
    snapshot: tokio::task::JoinHandle<RuntimeSnapshot>,
}

pub struct CoreEventStream {
    runtime: Arc<CoreRuntime>,
    rx: Receiver<CoreEvent>,
    fence: EventFence,
    seen: SignalMarks,
    lag: Option<u64>,
    recovery: Option<PendingRecovery>,
    retained: VecDeque<StreamEvent>,
    quota_revision: u64,
    #[cfg(yezi_desktop)]
    plugin_revision: u64,
}

impl CoreEventStream {
    pub fn new(runtime: Arc<CoreRuntime>) -> Self {
        Self::from_hub(runtime.clone(), &runtime.events)
    }

    pub fn from_hub(runtime: Arc<CoreRuntime>, hub: &EventHub) -> Self {
        let (rx, seen) = hub.subscribe_with_marks();
        Self {
            runtime,
            rx,
            seen,
            fence: hub.fence(),
            lag: None,
            recovery: None,
            retained: VecDeque::new(),
            quota_revision: 0,
            #[cfg(yezi_desktop)]
            plugin_revision: 0,
        }
    }

    fn live(&mut self, event: CoreEvent) -> StreamEvent {
        self.seen.observe(&event);
        StreamEvent {
            event,
            covered_by_snapshot: false,
        }
    }

    pub fn backlog(&self) -> usize {
        self.retained.len() + self.rx.len() + self.recovery.as_ref().map_or(0, |r| r.backlog.len())
    }

    fn is_covered_revision(&self, event: &CoreEvent) -> bool {
        match event {
            CoreEvent::QuotaUpdated(row) => {
                row.revision != 0 && row.revision <= self.quota_revision
            }
            #[cfg(yezi_desktop)]
            CoreEvent::PluginsChanged(revision) => *revision <= self.plugin_revision,
            _ => false,
        }
    }

    /// Drain only immediately available events; any recovery is performed by next().
    pub fn try_event(&mut self) -> Option<StreamEvent> {
        if let Some(ev) = self.retained.pop_front() {
            return Some(ev);
        }
        if self.lag.is_some() || self.recovery.is_some() {
            return None;
        }
        loop {
            match self.rx.try_recv() {
                Ok(ev) if self.is_covered_revision(&ev) => {}
                Ok(ev) => return Some(self.live(ev)),
                Err(TryRecvError::Lagged(n)) => {
                    self.lag = Some(n);
                    return None;
                }
                Err(_) => return None,
            }
        }
    }

    /// A cancelled read resumes the same recovery on the next call. `started`
    /// runs once per cut, before the snapshot is read.
    pub async fn next(&mut self, started: impl FnOnce(u64)) -> Option<BridgedEvent> {
        if let Some(ev) = self.retained.pop_front() {
            return Some(BridgedEvent::Event(ev));
        }
        if self.recovery.is_some() {
            return self.finish_recovery().await;
        }
        let skipped = if let Some(n) = self.lag.take() {
            n
        } else {
            loop {
                match self.rx.recv().await {
                    Ok(ev) if self.is_covered_revision(&ev) => {}
                    Ok(ev) => return Some(BridgedEvent::Event(self.live(ev))),
                    Err(RecvError::Closed) => return None,
                    Err(RecvError::Lagged(n)) => break n,
                }
            }
        };
        let (marks, backlog) = self.fence.cut(&mut self.rx);
        let missed_signals = marks.missed_since(&self.seen);
        self.seen = marks;
        let runtime = self.runtime.clone();
        let generation = runtime.next_snapshot_generation();
        started(generation);
        self.recovery = Some(PendingRecovery {
            skipped,
            backlog,
            missed_signals,
            snapshot: self.runtime.tokio.spawn_blocking(move || {
                let mut s = runtime.read_snapshot(generation);
                let incomplete = s.oauth_user.is_none() || s.host_quotas.is_none();
                #[cfg(yezi_desktop)]
                let incomplete = incomplete || s.cached_updates.is_none();
                if incomplete {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    runtime.read_missing_snapshot_fields(&mut s);
                }
                s
            }),
        });
        self.finish_recovery().await
    }

    async fn finish_recovery(&mut self) -> Option<BridgedEvent> {
        let result = (&mut self.recovery.as_mut()?.snapshot).await;
        let recovery = self.recovery.take()?;
        let snapshot = result.ok()?;
        self.retain_backlog(recovery.backlog, &snapshot);
        Some(BridgedEvent::Resync {
            skipped: recovery.skipped,
            snapshot,
            missed_signals: recovery.missed_signals,
        })
    }

    fn retain_backlog(&mut self, backlog: Vec<CoreEvent>, snapshot: &RuntimeSnapshot) {
        self.quota_revision = self.quota_revision.max(snapshot.quota_revision);
        #[cfg(yezi_desktop)]
        {
            self.plugin_revision = self.plugin_revision.max(snapshot.plugin_revision);
        }
        // Signals are replayed before retained frames. A pre-sync check start
        // must not undo the invalidation introduced by CatalogSynced.
        let boundary = backlog.iter().rposition(|event| {
            matches!(
                event,
                CoreEvent::UpdateCheckFinished(_) | CoreEvent::CatalogSynced
            )
        });
        #[cfg(yezi_desktop)]
        let restored: HashSet<_> = snapshot
            .downloads
            .iter()
            .map(|task| task.task_id.as_str())
            .collect();
        for (index, event) in backlog.into_iter().enumerate() {
            if self.is_covered_revision(&event) {
                continue;
            }
            let covered_by_snapshot = match &event {
                #[cfg(yezi_desktop)]
                CoreEvent::DownloadProgress(p) => {
                    restored.contains(crate::forge::canonical_lookup_id(&p.task_id).as_str())
                }
                #[cfg(not(yezi_desktop))]
                CoreEvent::DownloadProgress(_) => false,
                CoreEvent::IconReady(_) | CoreEvent::WatchUpdated(_) => false,
                CoreEvent::UpdateCheckProgress(_) | CoreEvent::UpdateItemFound(_) => {
                    if boundary.is_some_and(|end| index <= end) {
                        continue;
                    }
                    false
                }
                CoreEvent::QuotaUpdated(_) => false,
                #[cfg(yezi_desktop)]
                CoreEvent::PluginsChanged(_) => false,
                CoreEvent::OAuthExpired
                | CoreEvent::AffinityUpdated
                | CoreEvent::CatalogSynced
                | CoreEvent::UpdateCheckFinished(_) => continue,
            };
            self.retained.push_back(StreamEvent {
                event,
                covered_by_snapshot,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::UpdateCheckFinished;
    use crate::runtime::BootstrapOptions;

    fn setup() -> (tempfile::TempDir, Arc<CoreRuntime>) {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.path().into());
        opts.background_tasks = false;
        opts.init_logger = false;
        opts.register_protocol = false;
        let rt = CoreRuntime::bootstrap(opts).unwrap();
        (dir, rt)
    }

    #[tokio::test]
    async fn recovery_resumes_after_cancel_without_losing_the_cut_or_reordering_frames() {
        use futures_util::FutureExt;

        let (_dir, rt) = setup();
        let hub = EventHub::new(1);
        let mut stream = CoreEventStream::from_hub(rt.clone(), &hub);
        hub.emit(CoreEvent::AffinityUpdated);
        hub.emit(CoreEvent::WatchUpdated(
            crate::models::WatchUpdatedPayload {
                app_id: "org/tool".into(),
                version: "2".into(),
            },
        ));
        let mut cut = None;
        {
            // Prevent the blocking read from finishing on the first poll.
            let _db = rt.state.db().unwrap();
            let pending = stream.next(|generation| cut = Some(generation));
            assert!(pending.now_or_never().is_none());
        }
        let generation = cut.unwrap();
        hub.emit(CoreEvent::CatalogSynced);
        assert!(stream.try_event().is_none(), "live event overtook recovery");
        let Some(BridgedEvent::Resync {
            skipped: 1,
            snapshot,
            missed_signals,
        }) = stream.next(|_| panic!("second cut")).await
        else {
            panic!("lost recovery");
        };
        assert_eq!(snapshot.generation, generation);
        assert!(matches!(
            missed_signals.as_slice(),
            [CoreEvent::AffinityUpdated]
        ));
        assert!(matches!(stream.try_event().unwrap().event,
            CoreEvent::WatchUpdated(p) if p.app_id == "org/tool"));
        assert!(matches!(
            stream.try_event().unwrap().event,
            CoreEvent::CatalogSynced
        ));
        assert!(stream.try_event().is_none());
    }

    #[tokio::test]
    async fn recovery_keeps_quota_changes_and_logout_when_baseline_is_unreadable() {
        let (_dir, rt) = setup();
        rt.state
            .db()
            .unwrap()
            .conn()
            .execute_batch("DROP TABLE host_tokens")
            .unwrap();
        let mut stream = CoreEventStream::new(rt.clone());
        for _ in 0..EventHub::DEFAULT_CAPACITY {
            rt.events.emit(CoreEvent::AffinityUpdated);
        }
        rt.state
            .signals
            .notify_rate_limit_event(crate::models::HostQuotaEvent {
                resource: crate::models::QuotaResource::Search,
                host: "github.com".into(),
                rate_limit_remaining: Some(7),
                rate_limit_limit: Some(30),
                rate_limit_reset: None,
                revision: 0,
            });
        rt.state.signals.replace_oauth_session(None);
        let Some(BridgedEvent::Resync { snapshot, .. }) = stream.next(|_| {}).await else {
            panic!("expected recovery");
        };
        assert!(snapshot.host_quotas.is_none());
        let changes: Vec<_> = std::iter::from_fn(|| stream.try_event())
            .filter_map(|frame| match frame.event {
                CoreEvent::QuotaUpdated(q)
                    if q.resource == crate::models::QuotaResource::Search =>
                {
                    Some(q.rate_limit_remaining)
                }
                _ => None,
            })
            .collect();
        assert_eq!(changes, [Some(7), None]);
    }

    #[tokio::test]
    async fn recovery_filters_only_covered_positive_quota_revisions_in_the_buffer() {
        let (_dir, rt) = setup();
        let mut stream = CoreEventStream::new(rt.clone());
        for _ in 0..EventHub::DEFAULT_CAPACITY {
            rt.events.emit(CoreEvent::AffinityUpdated);
        }
        let mut quota = crate::models::HostQuotaEvent {
            resource: crate::models::QuotaResource::Search,
            host: "github.com".into(),
            rate_limit_remaining: Some(7),
            rate_limit_limit: Some(30),
            rate_limit_reset: None,
            revision: 0,
        };
        rt.state.signals.notify_rate_limit_event(quota.clone());
        quota.host = "unmarked.example".into();
        rt.events.emit(CoreEvent::QuotaUpdated(quota));
        let Some(BridgedEvent::Resync { snapshot, .. }) = stream.next(|_| {}).await else {
            panic!("expected recovery");
        };
        assert!(snapshot.quota_revision > 0);
        assert_eq!(
            snapshot.host_quotas.unwrap()[0].rate_limit_remaining,
            Some(7)
        );
        assert!(matches!(stream.try_event().unwrap().event,
            CoreEvent::QuotaUpdated(q) if q.host == "unmarked.example" && q.revision == 0));
        assert!(stream.try_event().is_none());
    }

    #[tokio::test]
    async fn overflows_replay_each_signal_once_and_keep_post_cut_events() {
        let (_dir, rt) = setup();
        let hub = EventHub::new(2);
        let mut stream = CoreEventStream::from_hub(rt, &hub);
        let mut last = 0;
        for _ in 0..2 {
            hub.emit(CoreEvent::OAuthExpired);
            hub.emit(CoreEvent::AffinityUpdated);
            hub.emit(CoreEvent::CatalogSynced);
            hub.emit(CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
                total_checked: 2,
                total_found: 1,
            }));
            let Some(BridgedEvent::Resync {
                skipped,
                snapshot,
                missed_signals,
            }) = stream
                .next(|_| {
                    // The replacement subscription already exists when the background read starts.
                    hub.emit(CoreEvent::CatalogSynced);
                })
                .await
            else {
                panic!("expected resync");
            };
            assert_eq!(skipped, 2);
            assert!(snapshot.generation > last);
            last = snapshot.generation;
            assert!(matches!(snapshot.oauth_user, Some(None)));
            assert!(snapshot.cached_updates.unwrap().is_empty());
            assert!(snapshot.host_quotas.unwrap().is_empty());
            assert!(snapshot.downloads.is_empty());
            assert!(
                matches!(missed_signals.as_slice(), [CoreEvent::OAuthExpired,
                CoreEvent::AffinityUpdated, CoreEvent::CatalogSynced, CoreEvent::UpdateCheckFinished(p)]
                if p.total_checked == 2 && p.total_found == 1)
            );
            assert!(matches!(
                stream.next(|_| unreachable!()).await,
                Some(BridgedEvent::Event(StreamEvent {
                    event: CoreEvent::CatalogSynced,
                    covered_by_snapshot: false
                }))
            ));
        }
        drop(hub);
        assert!(stream.next(|_| unreachable!()).await.is_none());
    }

    fn found(id: &str) -> CoreEvent {
        CoreEvent::UpdateItemFound(Arc::new(crate::models::UpdateItem {
            app_id: id.into(),
            app_name: "Tool".into(),
            current_version: "1".into(),
            latest_version: "2".into(),
            changelog: "notes".repeat(4096),
            release_target: None,
            icon: None,
            icon_bg: None,
        }))
    }

    fn start() -> CoreEvent {
        CoreEvent::UpdateCheckProgress(crate::events::UpdateCheckProgress {
            checked: 0,
            total: 1,
            app_id: String::new(),
            app_name: String::new(),
        })
    }

    #[tokio::test]
    async fn lag_keeps_only_current_updates_and_never_reopens_an_invalidated_check() {
        let (_dir, rt) = setup();
        let hub = EventHub::new(4);
        let mut slow = CoreEventStream::from_hub(rt.clone(), &hub);
        let mut live = CoreEventStream::from_hub(rt, &hub);
        for barrier in [
            CoreEvent::CatalogSynced,
            CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
                total_checked: 1,
                total_found: 1,
            }),
        ] {
            let fresh = found("org/current");
            for ev in [
                CoreEvent::AffinityUpdated,
                start(),
                found("org/stale"),
                barrier,
                fresh.clone(),
            ] {
                hub.emit(ev);
                assert!(live.try_event().is_some());
            }
            assert!(slow.try_event().is_none());
            let Some(BridgedEvent::Resync {
                skipped: 1,
                missed_signals,
                ..
            }) = slow.next(|_| hub.emit(found("org/late"))).await
            else {
                panic!("expected overflow");
            };
            assert_eq!(missed_signals.len(), 2);
            let CoreEvent::UpdateItemFound(original) = fresh else {
                unreachable!()
            };
            let CoreEvent::UpdateItemFound(retained) = slow.try_event().unwrap().event else {
                panic!("stale start or item escaped the recovery boundary");
            };
            assert!(Arc::ptr_eq(&retained, &original));
            let live_late = live.try_event().unwrap();
            let Some(BridgedEvent::Event(late)) = slow.next(|_| unreachable!()).await else {
                panic!("post-cut update lost");
            };
            assert!(!late.covered_by_snapshot);
            assert!(matches!((live_late.event, late.event),
                (CoreEvent::UpdateItemFound(a), CoreEvent::UpdateItemFound(b))
                    if b.app_id == "org/late" && Arc::ptr_eq(&a, &b)));
            assert_eq!(slow.backlog(), 0);
        }
    }

    #[tokio::test]
    async fn progress_coverage_ends_at_the_cut_and_preserves_attempts_and_file_verdicts() {
        use crate::models::{DownloadProgressPayload, DownloadState::*};
        let (_dir, rt) = setup();
        let hub = EventHub::new(4);
        let mut stream = CoreEventStream::from_hub(rt.clone(), &hub);
        let mut frame = DownloadProgressPayload {
            task_id: "ORG/Tool".into(),
            attempt_id: Some(7),
            downloaded_bytes: 30,
            total_bytes: 100,
            speed_bytes_per_sec: 2,
            state: Downloading,
            message: None,
            file_name: Some("tool.zip".into()),
        };
        rt.state.downloads.record_progress(&frame);
        hub.emit(CoreEvent::AffinityUpdated);
        for state in [Downloading, Verifying, Verified, Installing] {
            frame.state = state;
            hub.emit(CoreEvent::DownloadProgress(frame.clone()));
        }
        frame.file_name = None;
        frame.state = Cancelled;
        rt.state.downloads.record_progress(&frame);
        let Some(BridgedEvent::Resync { snapshot, .. }) = stream
            .next(|_| {
                frame.attempt_id = Some(8);
                frame.state = Downloading;
                hub.emit(CoreEvent::DownloadProgress(frame));
            })
            .await
        else {
            panic!("expected overflow")
        };
        assert_eq!(snapshot.downloads[0].state, Cancelled);
        assert_eq!(snapshot.downloads[0].file_name.as_deref(), Some("tool.zip"));
        for state in [Downloading, Verifying, Verified, Installing] {
            let delivery = stream.try_event().unwrap();
            assert!(delivery.covered_by_snapshot);
            assert!(matches!(delivery.event, CoreEvent::DownloadProgress(p)
                if p.state == state && p.attempt_id == Some(7)));
        }
        let retry = stream.try_event().unwrap();
        assert!(!retry.covered_by_snapshot);
        assert!(matches!(retry.event, CoreEvent::DownloadProgress(p)
            if p.state == Downloading && p.attempt_id == Some(8)));
    }

    #[tokio::test]
    async fn failed_snapshot_read_does_not_clear_updates_or_drop_live_frames() {
        let (_dir, rt) = setup();
        rt.state
            .db()
            .unwrap()
            .conn()
            .execute_batch("DROP TABLE update_results")
            .unwrap();
        let hub = EventHub::new(1);
        let mut stream = CoreEventStream::from_hub(rt, &hub);
        hub.emit(CoreEvent::AffinityUpdated);
        hub.emit(start());
        let Some(BridgedEvent::Resync { snapshot, .. }) =
            stream.next(|_| hub.emit(found("org/late"))).await
        else {
            panic!("expected recovery");
        };
        assert!(snapshot.cached_updates.is_none());
        assert!(snapshot.host_quotas.is_some());
        assert!(
            matches!(stream.try_event().unwrap().event, CoreEvent::UpdateCheckProgress(p) if p.checked == 0)
        );
        assert!(
            matches!(stream.try_event().unwrap().event, CoreEvent::UpdateItemFound(row) if row.app_id == "org/late")
        );
        assert!(stream.try_event().is_none());
    }

    #[tokio::test]
    async fn snapshot_omits_unreadable_fields_and_overlays_not_yet_persisted_quotas() {
        let (_dir, rt) = setup();
        let db = rt.state.db().unwrap();
        db.set_setting(crate::oauth::SETTING_OAUTH_USER, "invalid JSON")
            .unwrap();
        db.conn()
            .execute_batch("DROP TABLE update_results")
            .unwrap();
        db.update_host_rate_limit("github.com", Some(99), Some(100), None)
            .unwrap();
        drop(db);
        // Current-thread runner: quota worker cannot run before this synchronous read.
        rt.state
            .signals
            .notify_rate_limit_event(crate::models::HostQuotaEvent {
                resource: Default::default(),
                host: "github.com".into(),
                rate_limit_remaining: Some(10),
                rate_limit_limit: Some(100),
                revision: 0,
                rate_limit_reset: None,
            });
        let snapshot = rt.resync_snapshot();
        let json = serde_json::to_value(&snapshot).unwrap();
        assert!(json.get("oauth_user").is_none());
        assert!(json.get("cached_updates").is_none());
        assert_eq!(
            snapshot.host_quotas.unwrap()[0].rate_limit_remaining,
            Some(10)
        );
    }
}
