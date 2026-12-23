//! A marked subscription shared by the desktop clients. All snapshot IO runs on the
//! runtime that owns the database, never the UI executor polling this stream.
use crate::events::{CoreEvent, EventFence, EventHub, SignalMarks};
use crate::runtime::{CoreRuntime, RuntimeSnapshot};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::broadcast::{
    error::{RecvError, TryRecvError},
    Receiver,
};

pub enum BridgedEvent {
    Event(CoreEvent),
    Resync {
        skipped: u64,
        snapshot: RuntimeSnapshot,
        missed_signals: Vec<CoreEvent>,
    },
}

pub struct CoreEventStream {
    runtime: Arc<CoreRuntime>,
    rx: Receiver<CoreEvent>,
    fence: EventFence,
    seen: SignalMarks,
    lag: Option<u64>,
    retained: VecDeque<CoreEvent>,
    quota_revision: u64,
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
            retained: VecDeque::new(),
            quota_revision: 0,
        }
    }

    pub fn retained_len(&self) -> usize {
        self.retained.len()
    }
    pub fn backlog(&self) -> usize {
        self.retained.len() + self.rx.len()
    }

    fn is_covered_quota(&self, event: &CoreEvent) -> bool {
        matches!(event, CoreEvent::QuotaUpdated(row)
            if row.revision != 0 && row.revision <= self.quota_revision)
    }

    /// Drain only immediately available events; any recovery is performed by next().
    pub fn try_event(&mut self) -> Option<CoreEvent> {
        if let Some(ev) = self.retained.pop_front() {
            return Some(ev);
        }
        if self.lag.is_some() {
            return None;
        }
        loop {
            match self.rx.try_recv() {
                Ok(ev) if self.is_covered_quota(&ev) => {}
                Ok(ev) => {
                    self.seen.observe(&ev);
                    return Some(ev);
                }
                Err(TryRecvError::Lagged(n)) => {
                    self.lag = Some(n);
                    return None;
                }
                Err(_) => return None,
            }
        }
    }

    pub async fn next(&mut self, started: impl FnOnce(u64)) -> Option<BridgedEvent> {
        if let Some(ev) = self.retained.pop_front() {
            return Some(BridgedEvent::Event(ev));
        }
        let skipped = if let Some(n) = self.lag.take() {
            n
        } else {
            loop {
                match self.rx.recv().await {
                    Ok(ev) if self.is_covered_quota(&ev) => {}
                    Ok(ev) => {
                        self.seen.observe(&ev);
                        return Some(BridgedEvent::Event(ev));
                    }
                    Err(RecvError::Closed) => return None,
                    Err(RecvError::Lagged(n)) => break n,
                }
            }
        };
        let (marks, backlog) = self.fence.cut(&mut self.rx);
        let missed_signals = marks.missed_since(&self.seen);
        self.seen = marks;
        // Retained download frames may contain metadata not present in the snapshot.
        let finished = backlog
            .iter()
            .rposition(|ev| matches!(ev, CoreEvent::UpdateCheckFinished(_)));
        self.retained = backlog
            .into_iter()
            .enumerate()
            .filter_map(|(index, ev)| match &ev {
                CoreEvent::DownloadProgress(_)
                | CoreEvent::IconReady(_)
                | CoreEvent::WatchUpdated(_) => Some(ev),
                CoreEvent::UpdateCheckProgress(_) | CoreEvent::UpdateItemFound(_)
                    if finished.is_none_or(|end| index > end) =>
                {
                    Some(ev)
                }
                _ => None,
            })
            .collect();
        let runtime = self.runtime.clone();
        let generation = runtime.next_snapshot_generation();
        started(generation);
        let snapshot = self
            .runtime
            .tokio
            .spawn_blocking(move || {
                let mut s = runtime.read_snapshot(generation);
                if s.oauth_user.is_none() || s.cached_updates.is_none() || s.host_quotas.is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    let retry = runtime.read_snapshot(generation);
                    if s.oauth_user.is_none() {
                        s.oauth_user = retry.oauth_user;
                    }
                    if s.cached_updates.is_none() {
                        s.cached_updates = retry.cached_updates;
                    }
                    if s.host_quotas.is_none() {
                        s.host_quotas = retry.host_quotas;
                        s.quota_revision = retry.quota_revision;
                    }
                }
                s
            })
            .await
            .ok()?;
        self.quota_revision = self.quota_revision.max(snapshot.quota_revision);
        Some(BridgedEvent::Resync {
            skipped,
            snapshot,
            missed_signals,
        })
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
                Some(BridgedEvent::Event(CoreEvent::CatalogSynced))
            ));
        }
        drop(hub);
        assert!(stream.next(|_| unreachable!()).await.is_none());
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
