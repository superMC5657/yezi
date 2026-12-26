//! Ownership of cancellable workers, durable writes and drainable signal processors.
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
pub use tokio_util::sync::CancellationToken;
use tokio_util::task::{task_tracker::TaskTrackerToken, TaskTracker};

pub const ICON_NETWORK_LIMIT: usize = 8;
pub const CHECKSUM_NETWORK_LIMIT: usize = 6;

/// One token's lifetime covers the actual request, queued write, or running
/// blocking closure, not just the lifetime of the caller waiting for it.
#[must_use]
pub struct TaskAdmission(TaskTrackerToken);

impl TaskAdmission {
    async fn track<T>(self, work: impl Future<Output = T>) -> T {
        let _hold = self.0;
        work.await
    }

    pub fn spawn<T: Send + 'static>(
        self,
        handle: &Handle,
        work: impl Future<Output = T> + Send + 'static,
    ) -> JoinHandle<T> {
        handle.spawn(self.track(work))
    }

    pub fn spawn_blocking<T: Send + 'static>(
        self,
        handle: &Handle,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> JoinHandle<T> {
        handle.spawn_blocking(move || {
            let _hold = self.0;
            work()
        })
    }
}

/// Never rely on TaskTracker::close for admission: tokio-util expressly
/// permits spawning into a closed tracker.
pub struct RuntimeTasks {
    #[cfg(feature = "test-support")]
    max_background_task_bytes: std::sync::atomic::AtomicUsize,
    stopping: Mutex<bool>,
    background: TaskTracker,
    durable: TaskTracker,
    signals: TaskTracker,
    cancel: CancellationToken,
    drain_signals: CancellationToken,
    icon_network: Semaphore,
    checksum_network: Semaphore,
    icon_pruning: Arc<AtomicBool>,
}

impl Default for RuntimeTasks {
    fn default() -> Self {
        Self {
            #[cfg(feature = "test-support")]
            max_background_task_bytes: Default::default(),
            stopping: Mutex::new(false),
            background: TaskTracker::new(),
            durable: TaskTracker::new(),
            signals: TaskTracker::new(),
            cancel: CancellationToken::new(),
            drain_signals: CancellationToken::new(),
            icon_network: Semaphore::new(ICON_NETWORK_LIMIT),
            checksum_network: Semaphore::new(CHECKSUM_NETWORK_LIMIT),
            icon_pruning: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl RuntimeTasks {
    fn admit(&self, tracker: &TaskTracker) -> Option<TaskAdmission> {
        let stopping = self.stopping.lock().unwrap_or_else(|e| e.into_inner());
        (!*stopping).then(|| TaskAdmission(tracker.token()))
    }

    pub fn admit_durable(&self) -> Option<TaskAdmission> {
        self.admit(&self.durable)
    }

    pub fn spawn_durable<T: Send + 'static>(
        &self,
        handle: &Handle,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Option<JoinHandle<T>> {
        Some(self.admit_durable()?.spawn(handle, work))
    }

    pub fn cancellation(&self) -> CancellationToken {
        self.cancel.child_token()
    }

    pub fn spawn_background(
        &self,
        handle: &Handle,
        work: impl Future<Output = ()> + Send + 'static,
    ) -> Option<JoinHandle<()>> {
        let admission = self.admit(&self.background)?;
        let cancel = self.cancellation();
        let task = admission.track(async move {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {}
                _ = work => {}
            }
        });
        #[cfg(feature = "test-support")]
        self.max_background_task_bytes
            .fetch_max(std::mem::size_of_val(&task), Ordering::Relaxed);
        Some(handle.spawn(task))
    }

    #[cfg(feature = "test-support")]
    pub fn max_background_task_bytes(&self) -> usize {
        self.max_background_task_bytes.load(Ordering::Relaxed)
    }

    pub fn spawn_blocking_background<T: Send + 'static>(
        &self,
        handle: &Handle,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<JoinHandle<Option<T>>> {
        let admission = self.admit(&self.background)?;
        let cancel = self.cancellation();
        Some(admission.spawn_blocking(handle, move || (!cancel.is_cancelled()).then(work)))
    }

    pub fn spawn_signal_processor(
        &self,
        handle: &Handle,
        work: impl Future<Output = ()> + Send + 'static,
    ) {
        if let Some(admission) = self.admit(&self.signals) {
            admission.spawn(handle, work);
        }
    }

    pub fn signal_shutdown(&self) -> CancellationToken {
        self.drain_signals.child_token()
    }

    /// Stop admission before allowing wait() to observe an empty closed group.
    pub fn begin_shutdown(&self) {
        let mut stopping = self.stopping.lock().unwrap_or_else(|e| e.into_inner());
        *stopping = true;
        self.cancel.cancel();
        self.background.close();
        self.durable.close();
        self.signals.close();
    }

    /// Wait in this order so the quota/auth processors can consume signals
    /// produced by the last writes even if a sender clone survives forever.
    pub async fn drain(&self) {
        self.begin_shutdown();
        let drain_writes = async {
            self.durable.wait().await;
            self.drain_signals.cancel();
            self.signals.wait().await;
        };
        tokio::join!(self.background.wait(), drain_writes);
    }

    /// Best effort when an embedder drops Core without calling shutdown().
    pub fn close_on_drop(&self) {
        self.begin_shutdown();
        self.drain_signals.cancel();
    }

    pub fn is_empty(&self) -> bool {
        self.background.is_empty() && self.durable.is_empty() && self.signals.is_empty()
    }

    pub async fn wait_for_durable_work(&self) {
        self.durable.wait().await;
    }

    pub fn has_durable_work(&self) -> bool {
        !self.durable.is_empty()
    }

    pub fn icon_network(&self) -> &Semaphore {
        &self.icon_network
    }
    pub fn checksum_network(&self) -> &Semaphore {
        &self.checksum_network
    }

    pub fn try_icon_prune(&self) -> Option<IconPruneGuard> {
        self.icon_pruning
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| IconPruneGuard(self.icon_pruning.clone()))
    }
}

pub struct IconPruneGuard(Arc<AtomicBool>);
impl Drop for IconPruneGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
