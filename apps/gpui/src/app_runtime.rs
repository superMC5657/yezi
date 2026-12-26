//! Tokio 运行时与 GPUI 主线程执行器桥接、`CoreRuntime` 引导及 `CoreEvent` 事件泵。

use crate::ordered_writes::OrderedWrites;
use gpui::{App, AsyncApp, Context, Global, Task, WeakEntity};
use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::event_stream::{BridgedEvent, CoreEventStream};
use yezi_core::events::CoreEvent;
use yezi_core::runtime::{BootstrapError, BootstrapOptions, CoreRuntime, RuntimeSnapshot};
use yezi_core::services::ShellStartupSettings;

/// 挂在 GPUI 全局上下文上的核心运行时与 Tokio 线程池句柄。
#[derive(Clone)]
pub struct YeziGlobal {
    pub core: Arc<CoreRuntime>,
    pub tokio: Arc<tokio::runtime::Runtime>,
    pub startup: Arc<ShellStartupSettings>,
    pub(crate) writes: OrderedWrites,
    ui_prefs: Rc<RefCell<std::collections::HashMap<String, String>>>,
    pref_serials: Rc<RefCell<std::collections::HashMap<String, u64>>>,
}

impl Global for YeziGlobal {}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PrefOutcome {
    Committed,
    Superseded,
    Reverted,
}

impl YeziGlobal {
    /// 将 `CoreRuntime` 与多线程 Tokio `Runtime` 注册为 GPUI `Global`。
    pub(crate) fn init_with_startup(
        cx: &mut App,
        core: Arc<CoreRuntime>,
        tokio: Arc<tokio::runtime::Runtime>,
        startup: ShellStartupSettings,
        writes: OrderedWrites,
    ) {
        let ui_prefs = Rc::new(RefCell::new(startup.ui_prefs.clone()));
        cx.set_global(Self {
            core,
            tokio,
            startup: Arc::new(startup),
            writes,
            ui_prefs,
            pref_serials: Default::default(),
        });
    }

    #[cfg(test)]
    pub fn init(cx: &mut App, core: Arc<CoreRuntime>, tokio: Arc<tokio::runtime::Runtime>) {
        let startup = crate::prepare_startup(&core);
        Self::init_with_startup(cx, core, tokio, startup, OrderedWrites::default());
    }

    pub fn ui_pref(&self, key: &str) -> Option<String> {
        self.ui_prefs.borrow().get(key).cloned()
    }

    pub(crate) fn set_ui_pref(
        &self,
        cx: &App,
        key: &str,
        value: String,
    ) -> tokio::sync::oneshot::Receiver<PrefOutcome> {
        let fallback = self.startup.ui_prefs.get(key).cloned();
        self.ui_prefs
            .borrow_mut()
            .insert(key.to_owned(), value.clone());
        let key = key.to_owned();
        let serial = {
            let mut serials = self.pref_serials.borrow_mut();
            let current = serials.entry(key.clone()).or_default();
            *current = current.wrapping_add(1);
            *current
        };
        let pending = self.writes.enqueue_ui_pref(
            &self.tokio,
            Arc::clone(&self.core),
            key.clone(),
            value,
            fallback.clone(),
        );
        let cache = Rc::clone(&self.ui_prefs);
        let serials = Rc::clone(&self.pref_serials);
        let (sender, ack) = tokio::sync::oneshot::channel();
        cx.spawn(async move |_| {
            let settled = match pending.await {
                Ok(Ok(settled)) => settled,
                _ => crate::ordered_writes::SettledWrite {
                    result: Err(yezi_core::AppError::new("preference worker closed")),
                    committed: fallback,
                },
            };
            let outcome = if serials.borrow().get(&key) != Some(&serial) {
                PrefOutcome::Superseded
            } else if let Err(error) = settled.result {
                match settled.committed {
                    Some(value) => {
                        cache.borrow_mut().insert(key.clone(), value);
                    }
                    None => {
                        cache.borrow_mut().remove(&key);
                    }
                }
                log::warn!(target: "app", "failed to persist UI preference {key}: {error}");
                PrefOutcome::Reverted
            } else {
                PrefOutcome::Committed
            };
            let _ = sender.send(outcome);
        })
        .detach();
        ack
    }

    /// 读取已注册的全局运行时句柄。
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// 尝试读取全局运行时句柄（未引导前返回 `None`）。
    pub fn try_global(cx: &App) -> Option<&Self> {
        cx.try_global::<Self>()
    }
}

/// 创建多线程 Tokio 运行时，供 `yezi-core` 的全部异步 IO 与后台协程使用。
pub fn build_tokio_runtime() -> std::io::Result<Arc<tokio::runtime::Runtime>> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("yezi-tokio")
        .build()
        .map(Arc::new)
}

/// 在 Tokio 运行时上下文中同步引导 `CoreRuntime`。
pub fn bootstrap_core(
    tokio: &Arc<tokio::runtime::Runtime>,
    opts: BootstrapOptions,
) -> Result<Arc<CoreRuntime>, BootstrapError> {
    tokio.block_on(async move { CoreRuntime::bootstrap(opts) })
}

/// 启动期致命错误原生提示（Release Windows 下无控制台，避免静默退出或 panic）。
pub fn show_fatal_startup_error(title: &str, message: &str) {
    log::error!(target: "app", "{title}: {message}");

    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, utype: u32) -> i32;
        }

        const MB_OK: u32 = 0x0000_0000;
        const MB_ICONERROR: u32 = 0x0000_0010;

        let wide_msg = crate::single_instance::to_wide_null(message);
        let wide_title = crate::single_instance::to_wide_null(title);
        unsafe {
            MessageBoxW(
                0,
                wide_msg.as_ptr(),
                wide_title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display alert {:?} message {:?} as critical",
            title, message
        );
        let _ = std::process::Command::new("osascript")
            .args(["-e", &script])
            .status();
    }

    #[cfg(target_os = "linux")]
    {
        let launched = std::process::Command::new("zenity")
            .args(["--error", "--title", title, "--text", message])
            .status()
            .is_ok();
        if !launched {
            let _ = std::process::Command::new("kdialog")
                .args(["--error", message, "--title", title])
                .status();
        }
    }
}

/// A view's subscription to one replaceable read. Do not store persistent writes
/// or shared producers here: neither is owned by a visible consumer.
#[derive(Default)]
pub(crate) struct TaskSlot(Option<Task<()>>);

impl TaskSlot {
    pub(crate) fn replace(&mut self, task: Task<()>) {
        self.0 = Some(task);
    }

    pub(crate) fn cancel(&mut self) {
        self.0 = None;
    }
}

struct AbortOnDrop(Option<tokio::task::AbortHandle>);

impl AbortOnDrop {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            crate::frame_trace::count("24.read.abort");
            handle.abort();
        }
    }
}

/// 在 Tokio 线程池执行异步核心任务，并通过 `oneshot` 回到 GPUI 主线程更新 `Entity<T>`。
///
/// 若 `Entity<T>` 在异步任务完成前已被释放，弱引用升级失败时会安全丢弃结果且不 panic；
/// 若返回的 GPUI `Task` 被主动取消（drop），对应的 Tokio 任务也会被中止。
pub fn spawn_core<T, Fut, R, F>(cx: &mut Context<T>, fut: Fut, on_done: F) -> Task<()>
where
    T: 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Send + 'static,
    F: FnOnce(&mut T, R, &mut Context<T>) + 'static,
{
    let weak = cx.weak_entity();
    spawn_core_with(cx, weak, fut, on_done)
}

/// 与 [`spawn_core`] 相同，但接受任意 `&App` 与显式 [`WeakEntity<T>`]。
pub fn spawn_core_with<T, Fut, R, F>(
    cx: &App,
    entity: WeakEntity<T>,
    fut: Fut,
    on_done: F,
) -> Task<()>
where
    T: 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Send + 'static,
    F: FnOnce(&mut T, R, &mut Context<T>) + 'static,
{
    let global = YeziGlobal::global(cx);
    let core = Arc::clone(&global.core);
    let (tx, rx) = tokio::sync::oneshot::channel::<R>();
    let task = async move {
        let result = core.scope(fut).await;
        let _ = tx.send(result);
    };
    // UI 线程按值传递原始 Future 和包含作用域、结果回传的最终任务。
    #[cfg(test)]
    {
        fn check_dispatch_size<Input, Task>(_: &Task) {
            const {
                assert!(
                    std::mem::size_of::<Input>() < 8 * 1024,
                    "GPUI core future must be smaller than 8 KiB"
                );
                assert!(
                    std::mem::size_of::<Task>() < 16 * 1024,
                    "GPUI dispatch task must be smaller than 16 KiB"
                );
            }
        }
        check_dispatch_size::<Fut, _>(&task);
    }
    let join_handle = global.tokio.spawn(task);
    let mut abort_guard = AbortOnDrop(Some(join_handle.abort_handle()));

    cx.spawn(async move |cx: &mut AsyncApp| {
        let recv = rx.await;
        crate::frame_trace::count("wake.core_result");
        abort_guard.disarm();
        let Ok(result) = recv else {
            return;
        };
        let _ = entity.update(cx, |state, cx| {
            on_done(state, result, cx);
        });
    })
}

type CoreEventCallback = Rc<dyn Fn(&CoreEvent, bool, &mut App)>;
type ResyncCallback = Rc<dyn Fn(&RuntimeSnapshot, &mut App)>;

#[derive(Default)]
struct CoreEventRegistryInner {
    next_id: u64,
    event_listeners: Vec<(u64, CoreEventCallback)>,
    resync_listeners: Vec<(u64, ResyncCallback)>,
}

#[derive(Clone, Default)]
struct CoreEventRegistry(Rc<RefCell<CoreEventRegistryInner>>);

impl Global for CoreEventRegistry {}

fn ensure_registry(cx: &mut App) -> CoreEventRegistry {
    if !cx.has_global::<CoreEventRegistry>() {
        cx.set_global(CoreEventRegistry::default());
    }
    cx.global::<CoreEventRegistry>().clone()
}

/// [`on_core_event`] 与 [`on_resync_snapshot`] 返回的订阅句柄；Drop 时自动退订，可 `.detach()` 常驻。
#[must_use = "subscription is removed when dropped unless detached"]
pub struct CoreEventSubscription {
    registry: Option<CoreEventRegistry>,
    id: u64,
    is_resync: bool,
}

impl CoreEventSubscription {
    /// 脱离句柄生命周期控制，使监听器持续生效直至应用退出。
    pub fn detach(mut self) {
        self.registry = None;
    }
}

impl Drop for CoreEventSubscription {
    fn drop(&mut self) {
        if let Some(registry) = self.registry.take() {
            let mut inner = registry.0.borrow_mut();
            if self.is_resync {
                inner.resync_listeners.retain(|(id, _)| *id != self.id);
            } else {
                inner.event_listeners.retain(|(id, _)| *id != self.id);
            }
        }
    }
}

/// 原始监听器按接收顺序处理全部事件，含滞后后仍留在队列中的事件。
pub fn on_core_event<F>(cx: &mut App, handler: F) -> CoreEventSubscription
where
    F: Fn(&CoreEvent, &mut App) + 'static,
{
    on_core_event_with_coverage(cx, move |event, _, cx| handler(event, cx))
}

/// 第二个参数标识已由快照处理的进度，或恢复时补发的信号。
pub(crate) fn on_core_event_with_coverage<F>(cx: &mut App, handler: F) -> CoreEventSubscription
where
    F: Fn(&CoreEvent, bool, &mut App) + 'static,
{
    let registry = ensure_registry(cx);
    let id = {
        let mut inner = registry.0.borrow_mut();
        inner.next_id = inner.next_id.wrapping_add(1);
        let id = inner.next_id;
        inner.event_listeners.push((id, Rc::new(handler)));
        id
    };
    CoreEventSubscription {
        registry: Some(registry),
        id,
        is_resync: false,
    }
}

/// 注册事件总线滞后（`Lagged`）触发 `CoreRuntime::resync_snapshot()` 后的主线程回调。
pub fn on_resync_snapshot<F>(cx: &mut App, handler: F) -> CoreEventSubscription
where
    F: Fn(&RuntimeSnapshot, &mut App) + 'static,
{
    let registry = ensure_registry(cx);
    let id = {
        let mut inner = registry.0.borrow_mut();
        inner.next_id = inner.next_id.wrapping_add(1);
        let id = inner.next_id;
        inner.resync_listeners.push((id, Rc::new(handler)));
        id
    };
    CoreEventSubscription {
        registry: Some(registry),
        id,
        is_resync: true,
    }
}

fn dispatch_core_event(event: &CoreEvent, covered: bool, cx: &mut App) {
    crate::frame_trace::count(match event {
        CoreEvent::QuotaUpdated(_) => "event.quota",
        CoreEvent::WatchUpdated(_) => "event.watch",
        CoreEvent::OAuthExpired => "event.oauth",
        CoreEvent::AffinityUpdated => "event.affinity",
        CoreEvent::CatalogSynced => "event.catalog",
        CoreEvent::IconReady(_) => "event.icon",
        CoreEvent::DownloadProgress(_) => "event.download",
        CoreEvent::UpdateCheckProgress(_) => "event.update_progress",
        CoreEvent::UpdateItemFound(_) => "event.update_item",
        CoreEvent::UpdateCheckFinished(_) => "event.update_finished",
    });
    let listeners: Vec<CoreEventCallback> = {
        let registry = ensure_registry(cx);
        let inner = registry.0.borrow();
        inner
            .event_listeners
            .iter()
            .map(|(_, cb)| Rc::clone(cb))
            .collect()
    };
    for cb in listeners {
        crate::frame_trace::count("callback.event");
        cb(event, covered, cx);
    }
}

fn dispatch_resync_snapshot(snapshot: &RuntimeSnapshot, cx: &mut App) {
    let listeners: Vec<ResyncCallback> = {
        let registry = ensure_registry(cx);
        let inner = registry.0.borrow();
        inner
            .resync_listeners
            .iter()
            .map(|(_, cb)| Rc::clone(cb))
            .collect()
    };
    for cb in listeners {
        crate::frame_trace::count("callback.resync");
        cb(snapshot, cx);
    }
}

/// Poll the shared core stream on the foreground executor.
pub fn spawn_core_event_pump(cx: &mut App) -> Task<()> {
    let stream = CoreEventStream::new(YeziGlobal::global(cx).core.clone());
    spawn_core_event_pump_with_stream(stream, cx)
}

const MAX_BATCH_EVENTS: usize = 64;
const BATCH_BUDGET: std::time::Duration = std::time::Duration::from_millis(2);

pub(crate) fn spawn_core_event_pump_with_stream(
    mut stream: CoreEventStream,
    cx: &mut App,
) -> Task<()> {
    let _ = ensure_registry(cx);
    let mut retained = 0;
    let mut restored = std::collections::HashSet::new();
    cx.spawn(async move |cx: &mut AsyncApp| loop {
        let mut ui_fence = None;
        match stream
            .next(|_| {
                ui_fence = cx.update(|cx| {
                    crate::stores::AppStore::try_global(cx).map(|s| s.read(cx).recovery_versions())
                });
            })
            .await
        {
            Some(BridgedEvent::Event(mut event)) => {
                let deadline = cx.background_executor().now() + BATCH_BUDGET;
                let mut count = 0;
                cx.update(|cx| loop {
                    let covered = retained > 0
                        && matches!(&event, CoreEvent::DownloadProgress(p)
                        if restored.contains(&yezi_core::forge::canonical_lookup_id(&p.task_id)));
                    if retained > 0 {
                        retained -= 1;
                        if retained == 0 {
                            restored.clear();
                        }
                    }
                    dispatch_core_event(&event, covered, cx);
                    count += 1;
                    if count >= MAX_BATCH_EVENTS || cx.background_executor().now() >= deadline {
                        break;
                    }
                    match stream.try_event() {
                        Some(next) => event = next,
                        None => break,
                    }
                });
                if crate::frame_trace::enabled() {
                    crate::frame_trace::batch(count, stream.backlog());
                }
                tokio::task::yield_now().await;
            }
            Some(BridgedEvent::Resync {
                skipped,
                mut snapshot,
                missed_signals,
            }) => {
                crate::frame_trace::count("event.lagged");
                log::warn!(
                    target: "app",
                    "core event pump lagged by {skipped} events; resyncing snapshot"
                );
                // 已入队且已重建的进度只补齐缺失元数据，恢复回调期间新入队的事件仍须消费。
                retained = stream.retained_len();
                restored = snapshot
                    .downloads
                    .iter()
                    .map(|task| task.task_id.clone())
                    .collect();
                cx.update(|cx| {
                    if let (Some(before), Some(store)) =
                        (ui_fence, crate::stores::AppStore::try_global(cx))
                    {
                        let current = store.read(cx).recovery_versions();
                        if before.0 != current.0 {
                            snapshot.oauth_user = None;
                        }
                        if before.1 != current.1 {
                            snapshot.cached_updates = None;
                        }
                    }
                    dispatch_resync_snapshot(&snapshot, cx);
                    for event in missed_signals {
                        dispatch_core_event(&event, true, cx);
                    }
                });
                tokio::task::yield_now().await;
            }
            None => {
                crate::frame_trace::count("event.closed");
                log::debug!(target: "app", "core event hub closed; stopping event pump");
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, TestAppContext};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;
    use yezi_core::events::EventHub;
    use yezi_core::models::DownloadProgressPayload;

    fn test_runtime(tokio: &Arc<tokio::runtime::Runtime>) -> (tempfile::TempDir, Arc<CoreRuntime>) {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = bootstrap_core(tokio, opts).unwrap();
        (dir, core)
    }

    struct CounterEntity {
        value: usize,
        last_thread_id: Option<std::thread::ThreadId>,
    }

    #[test]
    fn bootstrap_core_returns_error_on_strict_db_failure_without_panicking() {
        let tokio = build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file_as_dir = dir.path().join("not-a-directory");
        std::fs::write(&file_as_dir, b"blocker").unwrap();

        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(file_as_dir);
        opts.background_tasks = false;
        opts.init_logger = false;

        let err = bootstrap_core(&tokio, opts)
            .err()
            .expect("strict_errors must return Err when yezi.db cannot be opened");
        assert!(matches!(err, BootstrapError::DatabaseOpen { .. }));
    }

    #[gpui::test]
    async fn spawn_core_updates_entity_on_main_thread(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tokio = build_tokio_runtime().unwrap();
        let (_dir, core) = test_runtime(&tokio);
        let main_thread = std::thread::current().id();

        let entity = cx.update(|cx| {
            YeziGlobal::init(cx, core, tokio);
            cx.new(|_| CounterEntity {
                value: 0,
                last_thread_id: None,
            })
        });

        cx.update(|cx| {
            entity.update(cx, |_, cx| {
                spawn_core(
                    cx,
                    async move {
                        let bg_thread = std::thread::current().id();
                        assert_ne!(bg_thread, main_thread);
                        42usize
                    },
                    |state, result, cx| {
                        state.value = result;
                        state.last_thread_id = Some(std::thread::current().id());
                        cx.notify();
                    },
                )
                .detach();
            });
        });

        cx.condition(&entity, |state, _| state.value == 42).await;

        cx.read(|cx| {
            let state = entity.read(cx);
            assert_eq!(state.value, 42);
            assert_eq!(state.last_thread_id, Some(main_thread));
        });
    }

    #[gpui::test]
    async fn spawn_core_drops_result_safely_when_entity_is_released(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tokio = build_tokio_runtime().unwrap();
        let (_dir, core) = test_runtime(&tokio);

        let (gate_tx, gate_rx) = tokio::sync::oneshot::channel::<()>();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let callback_called = Arc::new(AtomicBool::new(false));
        let cb_flag = Arc::clone(&callback_called);

        let (weak_entity, task) = cx.update(|cx| {
            YeziGlobal::init(cx, core, Arc::clone(&tokio));
            let entity = cx.new(|_| CounterEntity {
                value: 1,
                last_thread_id: None,
            });
            let weak = entity.downgrade();
            let task = entity.update(cx, |_, cx| {
                spawn_core(
                    cx,
                    async move {
                        let _ = gate_rx.await;
                        let _ = done_tx.send(());
                        99usize
                    },
                    move |state, result, _cx| {
                        cb_flag.store(true, Ordering::SeqCst);
                        state.value = result;
                    },
                )
            });
            // Dropping the sole strong Entity handle releases the entity before Tokio finishes.
            drop(entity);
            (weak, task)
        });

        cx.run_until_parked();
        assert!(weak_entity.upgrade().is_none());

        gate_tx.send(()).unwrap();
        done_rx.await.unwrap();
        task.await;
        cx.run_until_parked();
        assert!(
            !callback_called.load(Ordering::SeqCst),
            "on_done must not run after entity is released"
        );
    }

    fn progress(id: &str, bytes: u64) -> CoreEvent {
        CoreEvent::DownloadProgress(DownloadProgressPayload {
            attempt_id: None,
            task_id: id.to_owned(),
            downloaded_bytes: bytes,
            total_bytes: 512,
            speed_bytes_per_sec: 1,
            state: yezi_core::models::DownloadState::Downloading,
            message: None,
            file_name: None,
        })
    }

    #[gpui::test]
    async fn core_event_pump_batches_ordered_backlog_and_yields_to_foreground(
        cx: &mut TestAppContext,
    ) {
        use crate::frame_trace;
        use std::cell::Cell;

        let tokio = build_tokio_runtime().unwrap();
        let (_dir, core) = test_runtime(&tokio);
        let tx = yezi_core::events::EventHub::new(512);
        let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &tx);
        let events = Rc::new(RefCell::new(Vec::new()));
        let foreground_at = Rc::new(Cell::new(None));
        let (pump, listener) = cx.update(|cx| {
            let seen = events.clone();
            let foreground_at = foreground_at.clone();
            let listener = on_core_event(cx, move |event, cx| {
                let CoreEvent::DownloadProgress(payload) = event else {
                    unreachable!()
                };
                seen.borrow_mut().push(payload.downloaded_bytes);
                if payload.downloaded_bytes == 1 {
                    let seen = seen.clone();
                    let foreground_at = foreground_at.clone();
                    cx.spawn(async move |_| foreground_at.set(Some(seen.borrow().len())))
                        .detach();
                }
            });
            (spawn_core_event_pump_with_stream(rx, cx), listener)
        });
        tx.emit(progress("acme/a", 0));
        cx.run_until_parked();
        assert_eq!(events.take(), [0]);

        frame_trace::enable_for_test();
        for n in 1..=256 {
            tx.emit(progress("acme/a", n));
        }
        cx.run_until_parked();
        assert_eq!(*events.borrow(), (1..=256).collect::<Vec<_>>());
        assert_eq!(frame_trace::value("batch.events"), 256);
        assert!((4..256).contains(&frame_trace::value("batch.count")));
        assert!(frame_trace::value("batch.max") <= 64);
        assert!((1..256).contains(&foreground_at.get().unwrap()));

        drop(listener);
        tx.emit(progress("acme/a", 257));
        drop(tx);
        pump.await;
        assert_eq!(events.borrow().len(), 256);
        assert_eq!(frame_trace::value("batch.events"), 257);
        assert_eq!(frame_trace::value("event.closed"), 1);
    }

    #[gpui::test]
    async fn core_event_pump_keeps_command_completion_between_batches(cx: &mut TestAppContext) {
        use crate::stores::{AppStore, DownloadTaskStatus};
        use yezi_core::models::DownloadState;

        let tokio = build_tokio_runtime().unwrap();
        let (_dir, core) = test_runtime(&tokio);
        let tx = yezi_core::events::EventHub::new(128);
        let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &tx);
        let (store, pump, _listener) = cx.update(|cx| {
            let store = AppStore::init(cx);
            let listener = on_core_event(cx, |event, cx| {
                if matches!(event, CoreEvent::DownloadProgress(p) if p.downloaded_bytes == 1) {
                    cx.defer(|cx| {
                        AppStore::global(cx).clone().update(cx, |s, cx| {
                            assert_eq!(s.downloads.get("acme/a").unwrap().downloaded_bytes, 64);
                            s.downloads.mark_install_succeeded("acme/a");
                            cx.notify();
                        });
                    });
                }
            });
            (store, spawn_core_event_pump_with_stream(rx, cx), listener)
        });
        for n in 1..=65 {
            tx.emit(progress("acme/a", n));
        }
        for state in [DownloadState::Verified, DownloadState::Installing] {
            let CoreEvent::DownloadProgress(mut p) = progress("acme/a", 512) else {
                unreachable!()
            };
            p.state = state;
            tx.emit(CoreEvent::DownloadProgress(p));
        }
        drop(tx);
        pump.await;
        store.read_with(cx, |s, _| {
            let item = s.downloads.get("acme/a").unwrap();
            assert_eq!(item.status, DownloadTaskStatus::Completed);
            assert_eq!(item.verified, Some(true));
            assert_eq!(item.downloaded_bytes, 512);
            assert_eq!(s.downloads.active_count(), 0);
        });
    }

    #[gpui::test]
    async fn core_event_pump_keeps_verdict_before_installing_snapshot(cx: &mut TestAppContext) {
        use crate::stores::{AppStore, DownloadTaskStatus};
        use yezi_core::models::DownloadState;

        cx.executor().allow_parking();
        let tokio = build_tokio_runtime().unwrap();
        let (_dir, core) = test_runtime(&tokio);
        let tx = yezi_core::events::EventHub::new(2);
        let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &tx);
        tx.emit(CoreEvent::AffinityUpdated);
        for state in [DownloadState::Verified, DownloadState::Installing] {
            let CoreEvent::DownloadProgress(mut p) = progress("ACME/A", 512) else {
                unreachable!()
            };
            p.state = state;
            if state == DownloadState::Installing {
                p.downloaded_bytes = 0;
                p.total_bytes = 0;
                p.message = Some("installing".into());
            } else {
                p.message = Some("verified".into());
                p.file_name = Some("tool.zip".into());
            }
            core.state.downloads.record_progress(&p);
            tx.emit(CoreEvent::DownloadProgress(p));
        }
        drop(tx);
        let (store, pump) = cx.update(|cx| {
            (
                AppStore::init(cx),
                spawn_core_event_pump_with_stream(rx, cx),
            )
        });
        pump.await;
        store.read_with(cx, |s, _| {
            let item = s.downloads.get("acme/a").unwrap();
            assert_eq!(item.status, DownloadTaskStatus::Installing);
            assert_eq!(item.verified, Some(true));
            assert_eq!(item.message.as_deref(), Some("installing"));
            assert_eq!(item.asset_name, "tool.zip");
        });
    }

    #[gpui::test]
    async fn core_event_pump_counts_listener_time_towards_batch_budget(cx: &mut TestAppContext) {
        use crate::frame_trace;

        let tokio = build_tokio_runtime().unwrap();
        let (_dir, core) = test_runtime(&tokio);
        let tx = yezi_core::events::EventHub::new(16);
        let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &tx);
        for _ in 0..5 {
            tx.emit(CoreEvent::AffinityUpdated);
        }
        drop(tx);

        frame_trace::enable_for_test();
        let clock = cx.executor();
        let pump = cx.update(|cx| {
            on_core_event(cx, move |_, _| {
                clock.advance_clock(Duration::from_millis(1))
            })
            .detach();
            spawn_core_event_pump_with_stream(rx, cx)
        });
        pump.await;
        assert_eq!(frame_trace::value("batch.events"), 5);
        assert_eq!(frame_trace::value("batch.max"), 2);
        assert_eq!(frame_trace::value("batch.count"), 3);
        assert_eq!(frame_trace::value("event.closed"), 1);
    }

    #[gpui::test]
    async fn core_event_pump_commits_prefix_before_mid_batch_lag(cx: &mut TestAppContext) {
        use crate::stores::{AppStore, DownloadTaskStatus};
        use yezi_core::models::DownloadState;

        // Recovery really completes on Tokio's blocking pool, so its wake can cross threads.
        cx.executor().allow_parking();
        let tokio = build_tokio_runtime().unwrap();
        let (_dir, core) = test_runtime(&tokio);
        let CoreEvent::DownloadProgress(mut terminal) = progress("acme/done", 512) else {
            unreachable!();
        };
        terminal.state = DownloadState::Verified;
        core.state.downloads.record_progress(&terminal);

        let tx = yezi_core::events::EventHub::new(2);
        let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &tx);
        let order = Rc::new(RefCell::new(Vec::new()));
        let (store, pump, listener, resync) = cx.update(|cx| {
            let store = AppStore::init(cx);
            let tx = tx.clone();
            let seen = order.clone();
            let listener = on_core_event(cx, move |event, _| {
                let CoreEvent::DownloadProgress(p) = event else {
                    unreachable!()
                };
                seen.borrow_mut().push(p.downloaded_bytes);
                if p.downloaded_bytes == 1 {
                    // 在首次 recv 和下一次 try_recv 之间溢出。
                    tx.emit(progress("acme/prefix", 2));
                    tx.emit(progress("ACME/Done", 3));
                    tx.emit(progress("acme/peer", 4));
                }
            });
            let seen = order.clone();
            let resync = on_resync_snapshot(cx, move |_, cx| {
                let downloads = &AppStore::global(cx).read(cx).downloads;
                assert_eq!(downloads.get("acme/prefix").unwrap().downloaded_bytes, 1);
                assert_eq!(
                    downloads.get("acme/done").unwrap().status,
                    DownloadTaskStatus::Completed
                );
                seen.borrow_mut().push(0);
            });
            (
                store,
                spawn_core_event_pump_with_stream(rx, cx),
                listener,
                resync,
            )
        });
        tx.emit(progress("acme/prefix", 1));
        crate::test_support::wait_until(cx, |_| order.borrow().len() == 4);
        assert_eq!(*order.borrow(), [1, 0, 3, 4]);
        cx.read(|cx| {
            let downloads = &store.read(cx).downloads;
            assert_eq!(downloads.get("acme/peer").unwrap().downloaded_bytes, 4);
            let done = downloads.get("acme/done").unwrap();
            assert_eq!(done.status, DownloadTaskStatus::Completed);
            assert_eq!(done.downloaded_bytes, 512);
        });
        drop((listener, resync));
        tx.emit(progress("acme/done", 5));
        drop(tx);
        pump.await;
        cx.read(|cx| {
            assert_eq!(
                store
                    .read(cx)
                    .downloads
                    .get("acme/done")
                    .unwrap()
                    .downloaded_bytes,
                5
            )
        });
    }

    #[gpui::test]
    async fn core_event_pump_triggers_resync_snapshot_on_lagged(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let tokio = build_tokio_runtime().unwrap();
        let (_dir, core) = test_runtime(&tokio);

        // Register an in-flight download so `resync_snapshot()` returns verifiable state.
        let (_guard, _dl_rx) = core.state.downloads.register("acme/yezi-test");
        core.state
            .downloads
            .record_progress(&DownloadProgressPayload {
                attempt_id: None,
                task_id: "acme/yezi-test".to_string(),
                downloaded_bytes: 512,
                total_bytes: 1024,
                speed_bytes_per_sec: 256,
                state: yezi_core::models::DownloadState::Downloading,
                message: None,
                file_name: Some("yezi.zip".to_string()),
            });

        let small_hub = EventHub::new(2);
        let rx = yezi_core::event_stream::CoreEventStream::from_hub(core.clone(), &small_hub);

        let resync_count = Arc::new(AtomicUsize::new(0));
        let resync_download_count = Arc::new(AtomicUsize::new(0));
        let received_events = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));

        let rc = Arc::clone(&resync_count);
        let rdc = Arc::clone(&resync_download_count);
        let re = Arc::clone(&received_events);

        let _pump_task = cx.update(|cx| {
            YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
            on_resync_snapshot(cx, move |snapshot, _cx| {
                rc.fetch_add(1, Ordering::SeqCst);
                rdc.store(snapshot.downloads.len(), Ordering::SeqCst);
            })
            .detach();
            on_core_event(cx, move |ev, _cx| {
                let name = match ev {
                    CoreEvent::UpdateCheckProgress(_) => "AfterCut",
                    CoreEvent::OAuthExpired => "OAuthExpired",
                    CoreEvent::UpdateCheckFinished(_) => "UpdateCheckFinished",
                    CoreEvent::CatalogSynced => "CatalogSynced",
                    CoreEvent::AffinityUpdated => "AffinityUpdated",
                    _ => "Other",
                };
                re.lock().unwrap().push(name.to_string());
            })
            .detach();

            spawn_core_event_pump_with_stream(rx, cx)
        });

        // Overflow capacity=2 before the pump polls to force RecvError::Lagged.
        let (locked, ready) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let db = core.state.db.clone();
        let blocker = std::thread::spawn(move || {
            let _lock = db.lock().unwrap();
            locked.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5))
                .expect("foreground stalled on snapshot DB lock");
        });
        ready.recv().unwrap();
        small_hub.emit(CoreEvent::OAuthExpired);
        small_hub.emit(CoreEvent::OAuthExpired);
        small_hub.emit(CoreEvent::CatalogSynced);
        small_hub.emit(CoreEvent::AffinityUpdated);

        small_hub.emit(CoreEvent::UpdateCheckFinished(
            yezi_core::events::UpdateCheckFinished {
                total_checked: 4,
                total_found: 1,
            },
        ));
        cx.run_until_parked();
        assert_eq!(resync_count.load(Ordering::SeqCst), 0);
        // The foreground can process a newer publication before the DB read completes.
        small_hub.emit(CoreEvent::UpdateCheckProgress(
            yezi_core::events::UpdateCheckProgress {
                checked: 1,
                total: 2,
                app_id: "fresh/app".into(),
                app_name: "Fresh".into(),
            },
        ));
        release.send(()).unwrap();
        blocker.join().unwrap();
        crate::test_support::wait_until(cx, |_| received_events.lock().unwrap().len() == 5);

        assert_eq!(
            resync_count.load(Ordering::SeqCst),
            1,
            "Lagged must trigger resync_snapshot exactly once"
        );
        assert_eq!(
            resync_download_count.load(Ordering::SeqCst),
            1,
            "resync_snapshot must include the active download"
        );
        assert_eq!(
            *received_events.lock().unwrap(),
            [
                "OAuthExpired",
                "AffinityUpdated",
                "CatalogSynced",
                "UpdateCheckFinished",
                "AfterCut"
            ]
        );
    }
}

#[cfg(test)]
#[gpui::test]
fn issue24_slot_replacement_aborts_old_tokio_read_and_delivers_new(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext as _;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    struct Owner {
        read: TaskSlot,
        result: Option<&'static str>,
    }
    struct DropCheck(Arc<AtomicBool>);
    impl Drop for DropCheck {
        fn drop(&mut self) {
            self.0.store(true, SeqCst);
        }
    }

    cx.executor().allow_parking();
    let rt = build_tokio_runtime().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(rt.handle().clone());
    opts.data_dir = Some(temp.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = bootstrap_core(&rt, opts).unwrap();
    crate::test_support::use_offline_catalog_fixture(&core);
    let started = Arc::new(AtomicBool::new(false));
    let dropped = Arc::new(AtomicBool::new(false));
    let (release, held) = tokio::sync::oneshot::channel::<()>();
    let owner = cx.update(|cx| {
        YeziGlobal::init(cx, core, rt);
        crate::frame_trace::enable_for_test();
        let owner = cx.new(|_| Owner {
            read: TaskSlot::default(),
            result: None,
        });
        let (started, dropped) = (started.clone(), dropped.clone());
        owner.update(cx, |owner, cx| {
            let task = spawn_core(
                cx,
                async move {
                    let _drop = DropCheck(dropped);
                    started.store(true, SeqCst);
                    let _ = held.await;
                    "old"
                },
                |owner, value, _| owner.result = Some(value),
            );
            owner.read.replace(task);
        });
        owner
    });
    crate::test_support::wait_until(cx, |_| started.load(SeqCst));
    let replaced_at = std::time::Instant::now();
    cx.update(|cx| {
        owner.update(cx, |owner, cx| {
            let task = spawn_core(cx, async { "new" }, |owner, value, _| {
                owner.result = Some(value)
            });
            owner.read.replace(task);
        });
    });
    crate::test_support::wait_until(cx, |cx| {
        dropped.load(SeqCst) && owner.read(cx).result == Some("new")
    });
    assert!(release.send(()).is_err());
    assert_eq!(crate::frame_trace::value("24.read.abort"), 1);
    eprintln!(
        "YEZI24_REPLACED drop_ack_and_new_result_us={}",
        replaced_at.elapsed().as_micros()
    );
}
