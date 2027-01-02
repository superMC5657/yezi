//! 核心运行时引导与生命周期管理：[`CoreRuntime::bootstrap`] 与滞后快照重建。

use crate::config::{AppConfig, ReleaseChannel};
use crate::db::Database;
use crate::events::{CoreEvent, EventHub};
use crate::github::CatalogService;
use crate::mirror::MirrorManager;
use crate::{models, z_log, AppState};
#[cfg(yezi_desktop)]
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::mpsc;

/// Executor for callers that do not already own a Tokio runtime.
pub use tokio::runtime::Runtime as AsyncRuntime;

#[path = "startup_maintenance.rs"]
mod startup_maintenance;

pub use yezi_net::{
    resolve_platform_app_data_dir, resolve_platform_app_data_dir_for_os, RuntimePaths,
    RuntimeSignals,
};

/// [`CoreRuntime::bootstrap`] 引导选项。
#[derive(Debug, Clone)]
pub struct BootstrapOptions {
    /// Android 必填私有数据目录绝对路径。桌面显式路径优先于 YEZI_DATA_DIR 和平台默认值。
    pub data_dir: Option<PathBuf>,
    /// Android 必填私有缓存目录绝对路径。桌面默认 `<data_dir>/cache`。
    pub cache_dir: Option<PathBuf>,
    /// Directory containing the client-pinned offline plugin index and ZIPs.
    #[cfg(yezi_desktop)]
    pub plugin_resources: Option<PathBuf>,
    /// Android 必填私有日志目录绝对路径。桌面默认使用通道日志目录，指定数据目录时使用 `<data_dir>/logs`。
    pub log_dir: Option<PathBuf>,
    /// 显式覆写运行通道（[`ReleaseChannel::Stable`] 或 [`ReleaseChannel::Preview`]；缺省沿用内置 `config/yezi.toml` 的 `[app].channel`）。
    /// 仅影响数据/日志目录后缀、协议注册优先级与自更新通道，不改变任何业务语义。
    pub channel: Option<ReleaseChannel>,
    /// 派生后台工作协程所使用的 Tokio 运行时句柄。
    pub tokio: tokio::runtime::Handle,
    /// 是否启动延迟缓存维护与联网后台协程（静默清单同步、限额探针与画像同步）。
    /// 配额落库与 401 吊销信号协程不受此开关影响，始终随运行时启动，避免信号静默空转。
    pub background_tasks: bool,
    /// 是否在启动期尝试注册共享的 `yezi://` 深链协议。
    #[cfg(yezi_desktop)]
    pub register_protocol: bool,
    /// 使用内置滚动日志器。桌面在打开数据库前初始化，Android 在数据库与目录初始化
    /// 成功后绑定私有日志目录。使用外部日志器时关闭此选项。
    pub init_logger: bool,
}

impl BootstrapOptions {
    /// 默认开启后台任务和日志。桌面发布构建还会尝试注册协议。
    /// 不提前读取外部 `yezi.toml`，避免在通道注入或旧目录迁移前冻结全局配置。
    pub fn new(tokio: tokio::runtime::Handle) -> Self {
        Self {
            data_dir: None,
            cache_dir: None,
            #[cfg(yezi_desktop)]
            plugin_resources: None,
            log_dir: None,
            channel: None,
            tokio,
            background_tasks: true,
            #[cfg(yezi_desktop)]
            register_protocol: !cfg!(debug_assertions),
            init_logger: true,
        }
    }

    #[cfg(test)]
    pub(crate) fn isolated(root: &std::path::Path) -> Self {
        let mut opts = Self::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(root.to_owned());
        opts.cache_dir = Some(root.join("cache"));
        opts.log_dir = Some(root.join("logs"));
        opts.background_tasks = false;
        opts.init_logger = false;
        opts
    }

    /// 指定本实例运行通道，保留调用方的协议注册设置。
    pub fn with_channel(mut self, channel: ReleaseChannel) -> Self {
        self.channel = Some(channel);
        self
    }
}

/// 结合根配置与 `BootstrapOptions.channel` 计算本次引导生效的 [`AppConfig`]（不提前冻结外部配置）。
pub fn effective_app_config(opts: &BootstrapOptions) -> AppConfig {
    let base = crate::config::active_process_app_config();
    match opts.channel {
        Some(ch) => base.with_channel(ch),
        None => base,
    }
}

/// 滞后重同步权威快照（订阅者收到 `RecvError::Lagged` 后调用 [`CoreRuntime::resync_snapshot`] 获取）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct RuntimeSnapshot {
    #[cfg(yezi_desktop)]
    pub plugin_revision: u64,
    pub generation: u64,
    #[cfg(yezi_desktop)]
    pub downloads: Vec<models::DownloadTask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg(yezi_desktop)]
    pub cached_updates: Option<Vec<models::SharedUpdateItem>>,
    pub host_quotas: Option<Vec<models::HostQuotaEvent>>,
    #[serde(skip)]
    pub quota_revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oauth_user: Option<Option<crate::oauth::OAuthUser>>,
}

/// [`CoreRuntime::bootstrap`] 初始化失败错误。
#[derive(Debug, thiserror::Error)]
pub enum BootstrapError {
    #[error("invalid private {kind} directory '{path}': {reason}")]
    Directory {
        kind: &'static str,
        path: PathBuf,
        reason: String,
    },
    #[error("failed to open database '{path}': {reason}")]
    DatabaseOpen { path: PathBuf, reason: String },
    #[error("failed to open fallback in-memory database: {0}")]
    InMemoryDatabase(String),
    #[error("failed to initialize catalogs: {0}")]
    Catalog(#[from] crate::AppError),
}

#[cfg(yezi_desktop)]
fn data_dir_override(opts: &BootstrapOptions, env: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(dir) = opts.data_dir.as_ref().filter(|p| !p.as_os_str().is_empty()) {
        return Some(dir.clone());
    }
    env_data_dir(env)
}

#[cfg(yezi_desktop)]
pub(crate) fn env_data_dir(env: Option<&OsStr>) -> Option<PathBuf> {
    let env = env?.to_string_lossy();
    let trimmed = env.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

/// 按优先级解析应用数据目录：
/// `BootstrapOptions.data_dir` > `YEZI_DATA_DIR` > 平台目录 + 通道标识（`preview` 带 `.preview` 后缀）。
#[cfg(yezi_desktop)]
pub fn resolve_app_data_dir(opts: &BootstrapOptions) -> PathBuf {
    let app = effective_app_config(opts);
    let env_dir = std::env::var_os("YEZI_DATA_DIR");
    resolve_paths(opts, &app, env_dir.as_deref()).0.data_dir
}

#[cfg(any(test, feature = "test-isolated-config", not(yezi_desktop)))]
fn private_paths(opts: &BootstrapOptions) -> Result<RuntimePaths, BootstrapError> {
    fn directory(kind: &'static str, path: &Option<PathBuf>) -> Result<PathBuf, BootstrapError> {
        let path = path.clone().unwrap_or_default();
        let error = |reason| BootstrapError::Directory {
            kind,
            path: path.clone(),
            reason,
        };
        if !path.is_absolute() {
            return Err(error("absolute path required".into()));
        }
        // Creating the directory alone cannot detect a read-only mount.
        std::fs::create_dir_all(&path)
            .and_then(|()| tempfile::tempfile_in(&path))
            .map_err(|err| error(err.to_string()))?;
        Ok(path)
    }
    Ok(RuntimePaths {
        data_dir: directory("data", &opts.data_dir)?,
        cache_dir: directory("cache", &opts.cache_dir)?,
        log_dir: directory("log", &opts.log_dir)?,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectorySource {
    #[cfg(yezi_desktop)]
    Platform,
    #[cfg(yezi_desktop)]
    Override,
    Private,
}

/// 目录迁移后的启动上下文。单实例锁、外部日志器和数据库都使用同一组路径。
pub struct PreparedBootstrap {
    opts: BootstrapOptions,
    app: AppConfig,
    paths: RuntimePaths,
    source: DirectorySource,
    logging_ready: bool,
    startup_time: std::time::SystemTime,
}

impl PreparedBootstrap {
    pub fn data_dir(&self) -> &std::path::Path {
        &self.paths.data_dir
    }

    /// 仅主实例写配置和清理日志。挂载外部日志器时须在打开日志文件之前调用。
    pub fn prepare_logging(&mut self) -> &std::path::Path {
        if !self.logging_ready {
            #[cfg(yezi_desktop)]
            if self.source == DirectorySource::Platform {
                crate::config::prepare_user_config_file(&self.paths.data_dir);
            }
            z_log::prune(&self.paths.log_dir);
            self.logging_ready = true;
        }
        &self.paths.log_dir
    }
}

#[cfg(yezi_desktop)]
fn resolve_paths(
    opts: &BootstrapOptions,
    app: &AppConfig,
    env: Option<&OsStr>,
) -> (RuntimePaths, bool) {
    let explicit_data = data_dir_override(opts, env);
    let use_default_data = explicit_data.is_none();
    let data_dir = explicit_data.unwrap_or_else(|| resolve_platform_app_data_dir(app));
    let log_dir = opts
        .log_dir
        .as_ref()
        .filter(|p| !p.as_os_str().is_empty())
        .cloned()
        .unwrap_or_else(|| {
            if use_default_data {
                z_log::resolve_default_log_dir(&app.effective_identifier())
            } else {
                data_dir.join("logs")
            }
        });
    let cache_dir = opts
        .cache_dir
        .as_ref()
        .filter(|p| !p.as_os_str().is_empty())
        .cloned()
        .unwrap_or_else(|| data_dir.join("cache"));
    (
        RuntimePaths {
            data_dir,
            log_dir,
            cache_dir,
        },
        use_default_data,
    )
}

#[cfg(yezi_desktop)]
fn migrate_startup_dirs(opts: &BootstrapOptions, app: &AppConfig) -> (RuntimePaths, bool) {
    let _ = crate::config::set_process_channel(app.channel);
    let env_dir = std::env::var_os("YEZI_DATA_DIR");
    let (paths, use_default_data) = resolve_paths(opts, app, env_dir.as_deref());
    if use_default_data {
        let log_overridden = opts
            .log_dir
            .as_ref()
            .is_some_and(|p| !p.as_os_str().is_empty());
        crate::app_dirs::migrate_legacy_dirs_for_identifier(
            &app.effective_identifier(),
            true,
            !log_overridden,
        );
    }
    (paths, use_default_data)
}

/// 无 UI 依赖的核心运行时容器：持有隔离的 [`AppState`]、[`EventHub`]、路径集合与强类型发布通道。
pub struct CoreRuntime {
    #[cfg(yezi_desktop)]
    pub plugins: crate::services::plugins::PluginFacade,
    #[cfg(yezi_desktop)]
    window_writes: crate::services::window_writes::WindowWrites,
    #[cfg(yezi_desktop)]
    client_update_tasks: Arc<crate::services::client_update::ClientUpdateTasks>,
    pub(crate) tokio: tokio::runtime::Handle,
    generation: std::sync::atomic::AtomicU64,
    pub state: Arc<AppState>,
    pub events: Arc<EventHub>,
    pub paths: RuntimePaths,
    pub channel: ReleaseChannel,
    signals: RuntimeSignals,
    #[cfg(yezi_desktop)]
    protocol_registered: bool,
    _logger_guard: Option<z_log::LoggerGuard>,
}

fn saved_download_mirror(
    db: &Database,
    legacy_prefix: impl FnOnce() -> &'static str,
) -> Option<String> {
    let saved = db.get_setting("active_mirror").ok().flatten()?;
    if saved.trim() != "ghproxy" {
        return Some(saved);
    }
    let prefix = legacy_prefix();
    match db.migrate_legacy_mirror(&saved, prefix) {
        Ok(false) => db.get_setting("active_mirror").ok().flatten(),
        // 只读数据库仍沿用之前的有效地址，下次启动重试迁移。
        Ok(true) | Err(_) => Some(prefix.to_string()),
    }
}

impl Drop for CoreRuntime {
    fn drop(&mut self) {
        self.signals.tasks().close_on_drop();
    }
}

/// No shutdown depends on the last sender disappearing: process fallback
/// and concurrent requests can keep RuntimeSignals clones alive.
async fn next_drained<T>(
    rx: &mut mpsc::UnboundedReceiver<T>,
    stop: &yezi_net::lifecycle::CancellationToken,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = stop.cancelled() => {
            rx.close();
            rx.recv().await
        }
        value = rx.recv() => value,
    }
}

pub type DurableAdmission = yezi_net::lifecycle::TaskAdmission;

impl CoreRuntime {
    /// Shell event observers are runtime-owned reads. Cancelling them at exit
    /// breaks the bridge's AppHandle/CoreRuntime reference cycle.
    pub fn spawn_observer(
        &self,
        work: impl std::future::Future<Output = ()> + Send + 'static,
    ) -> bool {
        self.signals.spawn_managed(&self.tokio, work)
    }

    /// Reserve at the point the UI or a shell accepts a write, before any FIFO wait.
    pub fn admit_durable(&self) -> crate::AppResult<DurableAdmission> {
        self.signals
            .tasks()
            .admit_durable()
            .ok_or_else(|| crate::AppError::new("runtime is shutting down"))
    }

    /// A false result is an incomplete drain, never a successful shutdown.
    pub async fn shutdown(&self) -> bool {
        self.shutdown_within(std::time::Duration::from_secs(2))
            .await
    }

    pub async fn shutdown_within(&self, maximum: std::time::Duration) -> bool {
        let tasks = self.signals.tasks();
        tasks.begin_shutdown();
        #[cfg(yezi_desktop)]
        self.window_writes.close();
        tokio::time::timeout(maximum, async {
            #[cfg(yezi_desktop)]
            tokio::join!(tasks.drain(), self.plugins.shutdown());
            #[cfg(not(yezi_desktop))]
            tasks.drain().await;
        })
        .await
        .is_ok()
    }

    /// Short cache/network exit budget. A durable operation that exceeded
    /// it is allowed to finish off the UI loop, not silently abandoned.
    pub async fn finish_shell_shutdown(&self) -> bool {
        if self.shutdown().await {
            return true;
        }
        if self.has_durable_work() {
            log::warn!(target: "app", "waiting for accepted writes before exit");
            self.signals.tasks().wait_for_durable_work().await;
            return self.shutdown().await;
        }
        false
    }

    /// Desktop final-exit paths no longer run a live UI loop. Keep the last
    /// runtime wait in Core; normal event handling must use the async entry.
    #[cfg(yezi_desktop)]
    pub fn finish_after_ui_exit(&self) -> bool {
        self.tokio.block_on(self.finish_shell_shutdown())
    }

    pub fn has_durable_work(&self) -> bool {
        self.signals.tasks().has_durable_work()
    }

    /// Move a shell's synchronous write off the UI thread without coupling
    /// its completion to the IPC receipt or to cancellable background reads.
    pub async fn durable_blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> crate::AppResult<T> + Send + 'static,
    ) -> crate::AppResult<T> {
        self.admit_durable()?
            .spawn_blocking(&self.tokio, work)
            .await
            .map_err(|err| crate::AppError::new(err.to_string()))?
    }

    /// Run a synchronous facade operation on the runtime's blocking pool.
    pub async fn blocking<T: Send + 'static>(
        &self,
        operation: impl FnOnce() -> crate::AppResult<T> + Send + 'static,
    ) -> crate::AppResult<T> {
        self.tokio
            .spawn_blocking(operation)
            .await
            .map_err(|error| crate::AppError::new(error.to_string()))?
    }

    /// 在加载全局配置与打开日志文件前完成目录迁移。
    #[cfg(yezi_desktop)]
    pub fn prepare(opts: BootstrapOptions) -> PreparedBootstrap {
        let startup_time = std::time::SystemTime::now();
        z_log::install_panic_hook();
        let app = effective_app_config(&opts);
        let (paths, use_default_data) = migrate_startup_dirs(&opts, &app);
        PreparedBootstrap {
            logging_ready: false,
            opts,
            app,
            paths,
            source: if use_default_data {
                DirectorySource::Platform
            } else {
                DirectorySource::Override
            },
            startup_time,
        }
    }

    #[cfg(any(test, feature = "test-isolated-config", not(yezi_desktop)))]
    fn prepare_private(opts: BootstrapOptions) -> Result<PreparedBootstrap, BootstrapError> {
        let paths = private_paths(&opts)?;
        let app = effective_app_config(&opts);
        let _ = crate::config::set_process_channel(app.channel);
        z_log::install_panic_hook();
        Ok(PreparedBootstrap {
            opts,
            app,
            paths,
            source: DirectorySource::Private,
            logging_ready: false,
            startup_time: std::time::SystemTime::now(),
        })
    }

    /// 引导并构造隔离的核心运行时实例。移动端必须提供私有数据、缓存与日志的绝对路径。
    pub fn bootstrap(opts: BootstrapOptions) -> Result<Arc<Self>, BootstrapError> {
        #[cfg(yezi_desktop)]
        let result = Self::bootstrap_prepared(Self::prepare(opts));
        #[cfg(not(yezi_desktop))]
        let result = Self::bootstrap_private(opts);
        result
    }

    /// 移动壳与宿主契约测试共用私有目录校验和严格的磁盘数据库启动路径。
    #[cfg(any(feature = "test-isolated-config", not(yezi_desktop)))]
    pub fn bootstrap_private(opts: BootstrapOptions) -> Result<Arc<Self>, BootstrapError> {
        Self::bootstrap_prepared(Self::prepare_private(opts)?)
    }

    /// 使用已准备的目录引导核心。外部日志器应在此之前挂载。
    pub fn bootstrap_prepared(prepared: PreparedBootstrap) -> Result<Arc<Self>, BootstrapError> {
        Self::initialize(
            prepared,
            #[cfg(yezi_desktop)]
            yezi_plugins::Policy::default(),
        )
    }

    pub(crate) fn initialize(
        mut prepared: PreparedBootstrap,
        #[cfg(yezi_desktop)] policy: yezi_plugins::Policy,
    ) -> Result<Arc<Self>, BootstrapError> {
        prepared.prepare_logging();
        let PreparedBootstrap {
            logging_ready: _,
            opts,
            app,
            paths,
            source,
            startup_time,
        } = prepared;
        // 同步引导也可能由 UI 主线程调用，让两端的初始化都使用显式传入的运行时。
        let _context = opts.tokio.enter();
        let channel = app.channel;
        let data_dir = paths.data_dir.clone();
        let cache_dir = paths.cache_dir.clone();
        let private = source == DirectorySource::Private;
        let desktop_logger = if opts.init_logger && !private {
            z_log::init_standalone(&paths.log_dir).ok()
        } else {
            None
        };

        // 冻结启动期外部 env 代理并取首个快照摘要；此后运行期按快照实时感知系统代理变化。
        let tasks = Arc::<yezi_net::lifecycle::RuntimeTasks>::default();
        let net = Arc::new(yezi_net::context::NetContext::with_runtime(
            opts.tokio.clone(),
            tasks.clone(),
        ));
        let proxy_summary = net.capture_startup_proxy(opts.background_tasks);

        let _ = std::fs::create_dir_all(&data_dir);
        let db_path = data_dir.join("yezi.db");

        let config_source = crate::config::config_source_summary();
        let strict_errors = private || crate::config::is_strict_errors();

        let (db, db_mode, db_fallback_err) = match Database::open(&db_path) {
            Ok(db) => (db, "disk", None),
            Err(open_err) => {
                if strict_errors {
                    return Err(BootstrapError::DatabaseOpen {
                        path: db_path,
                        reason: open_err.to_string(),
                    });
                }
                let mem_db = Database::open_in_memory()
                    .map_err(|e| BootstrapError::InMemoryDatabase(e.to_string()))?;
                (mem_db, "memory", Some(open_err.to_string()))
            }
        };

        let saved_token = crate::oauth::resolve_github_token(&db, &Mutex::new(None));
        let saved_mirror = saved_download_mirror(&db, crate::config::legacy_mirror_for_migration);

        // 启动先按生效来源校准快照和本地收录，再向界面交付首帧（零网络）。
        let catalog = CatalogService::new_empty();
        crate::services::catalog_sync::initialize_catalog(
            &catalog,
            &db,
            &crate::config::get_project_config().catalog,
        )?;
        let logger_guard = if private && opts.init_logger {
            Some(
                z_log::init_private(&paths.log_dir).map_err(|err| BootstrapError::Directory {
                    kind: "log",
                    path: paths.log_dir.clone(),
                    reason: err.to_string(),
                })?,
            )
        } else {
            desktop_logger
        };
        let mut mirror = MirrorManager::new();
        if let Some(ref m_id) = saved_mirror {
            mirror.apply_initial_mirror(m_id);
        }
        let mirror_summary = mirror.active_summary();

        let events = Arc::new(EventHub::default());
        let (quota_tx, quota_rx) = mpsc::unbounded_channel::<yezi_net::signals::QuotaWrite>();
        let (auth_tx, mut auth_rx) = mpsc::unbounded_channel::<u64>();
        let signals = RuntimeSignals::with_channels_in(Arc::clone(&events), quota_tx, auth_tx, net)
            .with_runtime_tasks(tasks);
        let saved_oauth = db
            .get_setting(crate::oauth::SETTING_OAUTH_TOKEN)
            .ok()
            .flatten();
        signals.replace_oauth_session_with_fallback(
            saved_oauth
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            saved_token.as_deref(),
        );

        let db_arc = Arc::new(Mutex::new(db));
        let state = Arc::new(AppState {
            #[cfg(yezi_desktop)]
            plugin_session: Default::default(),
            #[cfg(feature = "test-isolated-config")]
            draft_api: Default::default(),
            #[cfg(all(test, target_os = "linux"))]
            deb_test_system: crate::installer::DebSandbox::current()
                .map(std::sync::OnceLock::from)
                .unwrap_or_default(),
            db: Arc::clone(&db_arc),
            catalog,
            mirror: Mutex::new(mirror),
            social_clock: Mutex::default(),
            device_login: Mutex::default(),
            apk_tasks: Mutex::default(),
            file_exports: Mutex::default(),
            github_token: Mutex::new(saved_token.clone()),
            sync_lock: tokio::sync::Mutex::new(()),
            #[cfg(yezi_desktop)]
            shared_scan_roots: Default::default(),
            startup_catalog_synced: Default::default(),
            login_notice: Default::default(),
            #[cfg(yezi_desktop)]
            downloads: crate::installer::DownloadRegistry::new(),
            // Stable, preview and custom databases operate on the same OS resources.
            // Do not silently fall back to process-local locking on filesystem errors.
            #[cfg(yezi_desktop)]
            install_locks: crate::installer::InstallLockRegistry::with_lock_directory(
                if cfg!(any(test, feature = "test-isolated-config")) {
                    data_dir.join(".operation-locks")
                } else {
                    crate::installer::coordination::default_lock_directory()
                },
            ),
            #[cfg(yezi_desktop)]
            inventory_scan: tokio::sync::Mutex::new(()),
            data_dir,
            cache_dir,
            channel,
            events: Arc::clone(&events),
            signals: signals.clone(),
        });

        #[cfg(yezi_desktop)]
        let plugins = crate::services::plugins::PluginFacade::new(
            &state,
            opts.tokio.clone(),
            opts.plugin_resources.clone(),
            policy,
        );

        #[cfg(yezi_desktop)]
        if let Err(error) = crate::installer::startup::reconcile(state.as_ref()) {
            log::warn!("未完成的安装或恢复记录需要人工核对：{error}");
        }
        z_log::log_startup_banner(&z_log::StartupBanner {
            config_source,
            proxy: &proxy_summary,
            mirror: &mirror_summary,
            strict_errors,
            db_mode,
        });
        if let Some(reason) = db_fallback_err {
            let mut ev = z_log::WideEvent::new("app", "db open failed fallback to in-memory");
            ev.field("db_mode", db_mode)
                .field("reason", crate::log_support::short_reason(&reason));
            ev.error();
        }
        for warn_msg in crate::config::take_startup_warnings() {
            log::warn!(target: "app", "{}", warn_msg);
        }

        // 测试和隔离数据目录不修改宿主机协议关联。
        #[cfg(yezi_desktop)]
        let protocol_registered = if opts.register_protocol
            && source == DirectorySource::Platform
            && !cfg!(any(test, feature = "test-isolated-config"))
        {
            match crate::deeplink::sync_windows_protocol(
                channel,
                crate::deeplink::ProtocolAction::Register,
            ) {
                Ok(registered) => registered,
                Err(err) => {
                    log::warn!(target: "app", "register yezi:// protocol failed: {err}");
                    false
                }
            }
        } else {
            false
        };

        // Signal processors are drainable, not cancellable: the last
        // durable operation can still enqueue a quota or OAuth update.
        {
            let tasks = signals.tasks();
            tasks.spawn_signal_processor(
                &opts.tokio,
                crate::quota_writer::run(
                    quota_rx,
                    tasks.signal_shutdown(),
                    Arc::clone(&db_arc),
                    signals.clone(),
                ),
            );

            let auth_stop = tasks.signal_shutdown();
            let auth_hub = Arc::clone(&events);
            let weak_state: Weak<AppState> = Arc::downgrade(&state);
            tasks.spawn_signal_processor(&opts.tokio, async move {
                while let Some(generation) = next_drained(&mut auth_rx, &auth_stop).await {
                    let Some(state) = weak_state.upgrade() else {
                        break;
                    };
                    let auth_hub = Arc::clone(&auth_hub);
                    let _ = tokio::task::spawn_blocking(move || {
                        let Ok(db) = state.db.lock() else { return };
                        // Recheck under the credential-write lock: a queued 401
                        // may belong to a superseded OAuth session.
                        if !state.signals.is_auth_generation(generation) {
                            return;
                        }
                        if let Ok(fallback) = crate::oauth::revoke_oauth_session(
                            &state.catalog.context,
                            &db,
                            &state.github_token,
                            crate::oauth::RevokeReason::AuthExpired401,
                        ) {
                            state
                                .signals
                                .replace_oauth_session_with_fallback(None, fallback.as_deref());
                            state
                                .social_clock
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .reset();
                            #[cfg(yezi_desktop)]
                            state.plugin_session_changed();
                            auth_hub.emit(CoreEvent::OAuthExpired);
                        }
                    })
                    .await;
                }
            });
        }

        if opts.background_tasks {
            let maintenance = startup_maintenance::CacheMaintenance {
                db: Arc::downgrade(&db_arc),
                data_dir: paths.data_dir.clone(),
                cache_dir: paths.cache_dir.clone(),
                startup_time,
                context: Arc::clone(&state.catalog.context),
                tasks: Arc::clone(signals.tasks()),
                cancel: signals.tasks().cancellation(),
            };
            startup_maintenance::spawn_periodic_maintenance(&opts.tokio, &signals, move |first| {
                maintenance.run(first);
            });

            let sync_hub = Arc::clone(&events);
            let state_for_sync = Arc::clone(&state);
            // 在信号作用域和取消逻辑包装前装箱，限制启动线程按值传递的任务大小。
            let catalog_sync = Box::pin(async move {
                let notify = || {
                    state_for_sync.startup_catalog_synced.mark();
                    sync_hub.emit(CoreEvent::CatalogSynced);
                };
                if crate::services::run_sync_catalog(&state_for_sync, false)
                    .await
                    .is_ok_and(|r| r.updated)
                {
                    notify();
                }
                // 先发布清单并完成转正，再查询仍在本地库中的仓库。
                crate::services::keep_local_releases_fresh(
                    &state_for_sync,
                    crate::github::GITHUB_API_BASE,
                    crate::services::LOCAL_RELEASE_CHECK_PERIOD,
                    notify,
                )
                .await;
            });
            signals.spawn_managed(&opts.tokio, catalog_sync);

            let init_token = saved_token;
            let db_for_startup_affinity = Arc::clone(&db_arc);
            let signals_for_probe = signals.clone();
            let startup_probe = Box::pin(async move {
                crate::probe_and_announce_rate_limit_with(
                    Some(&signals_for_probe),
                    init_token.as_deref(),
                )
                .await;
                if let Some(ref tok) = init_token {
                    let should_sync = db_for_startup_affinity.lock().ok().is_some_and(|db| {
                        crate::recommend::should_sync_affinity(&db, crate::now_secs())
                    });
                    if should_sync
                        && crate::recommend::sync_github_affinity_signals_bg(
                            &db_for_startup_affinity,
                            tok,
                            None,
                        )
                        .await
                        .is_ok()
                    {
                        signals_for_probe.notify_affinity_updated();
                    }
                }
            });
            signals.spawn_managed(&opts.tokio, startup_probe);
        }

        Ok(Arc::new(Self {
            #[cfg(yezi_desktop)]
            plugins,
            #[cfg(yezi_desktop)]
            window_writes: Default::default(),
            #[cfg(yezi_desktop)]
            client_update_tasks: Arc::default(),
            tokio: opts.tokio.clone(),
            generation: 0.into(),
            state,
            events,
            paths,
            channel,
            signals,
            #[cfg(yezi_desktop)]
            protocol_registered,
            _logger_guard: logger_guard,
        }))
    }

    /// Aggregate local startup data off the shell thread; inventory and catalog are independent.
    pub async fn startup_snapshot(
        &self,
        prepared_settings: Option<Arc<crate::services::ShellStartupSettings>>,
    ) -> crate::AppResult<crate::services::StartupSnapshot> {
        let state = Arc::clone(&self.state);
        let generation = self.next_snapshot_generation();
        self.blocking(move || {
            Ok(crate::services::startup::read(
                &state,
                generation,
                prepared_settings.as_deref(),
            ))
        })
        .await
    }

    /// Recheck after the shell listener is registered; the initial read can precede that listener.
    pub fn startup_catalog_sync_token(&self) -> Option<u64> {
        self.state.startup_catalog_synced.pending()
    }

    /// Clear only the marker successfully delivered to a live shell.
    pub fn acknowledge_startup_catalog_sync(&self, token: u64) -> bool {
        self.state.startup_catalog_synced.acknowledge(token)
    }

    /// 在订阅端收到 `RecvError::Lagged(n)` 后重建权威状态快照。
    pub fn resync_snapshot(&self) -> RuntimeSnapshot {
        self.read_snapshot(self.next_snapshot_generation())
    }

    pub(crate) fn next_snapshot_generation(&self) -> u64 {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1
    }

    pub(crate) fn read_snapshot(&self, generation: u64) -> RuntimeSnapshot {
        let mut snapshot = RuntimeSnapshot {
            #[cfg(yezi_desktop)]
            plugin_revision: self.plugins.revision(),
            generation,
            #[cfg(yezi_desktop)]
            downloads: self.state.downloads.snapshot(),
            #[cfg(yezi_desktop)]
            cached_updates: None,
            host_quotas: None,
            quota_revision: 0,
            oauth_user: None,
        };
        self.read_missing_snapshot_fields(&mut snapshot);
        snapshot
    }

    /// 重试只读取未知字段，已确认的空集合、身份与配额修订号保持在首次读取的位置。
    pub(crate) fn read_missing_snapshot_fields(&self, snapshot: &mut RuntimeSnapshot) {
        #[cfg(yezi_desktop)]
        if snapshot.cached_updates.is_none() {
            snapshot.cached_updates =
                crate::services::updates_check::get_cached_updates(&self.state).ok();
        }
        if snapshot.host_quotas.is_none() {
            if let Some((rows, revision)) = self
                .signals
                .quota_snapshot_marked(|| self.state.db().ok()?.list_host_quotas().ok())
            {
                snapshot.host_quotas = Some(rows);
                snapshot.quota_revision = revision;
            }
        }
        if snapshot.oauth_user.is_none() {
            snapshot.oauth_user = self.state.db().ok().and_then(|db| {
                let (user, token) = crate::oauth::read_oauth_user_snapshot(&db).ok()?;
                if user.is_none() && token {
                    None
                } else {
                    Some(user)
                }
            });
        }
    }

    /// 在当前运行时的任务局部信号作用域内执行异步操作。
    pub async fn scope<F: std::future::Future>(&self, fut: F) -> F::Output {
        self.state.scope(fut).await
    }

    /// 触发 401 会话吊销并广播 `CoreEvent::OAuthExpired`。
    pub fn notify_auth_expired(&self) {
        self.signals.notify_auth_expired();
    }

    /// 上报主机速率限制头至本运行时的配额落库工作协程。
    pub fn notify_rate_limit(&self, host: &str, headers: &reqwest::header::HeaderMap) {
        crate::notify_rate_limit_with(Some(&self.signals), host, headers);
    }

    /// 广播亲和度画像变更事件。
    pub fn notify_affinity_updated(&self) {
        self.signals.notify_affinity_updated();
    }

    /// 本实例引导期是否实际执行了 `yezi://` 协议注册。
    #[cfg(yezi_desktop)]
    pub fn protocol_registered(&self) -> bool {
        self.protocol_registered
    }

    /// 目录搜索、精选、分类与清单同步门面。
    pub fn catalog(&self) -> crate::services::CatalogFacade {
        crate::services::CatalogFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 应用详情、相似推荐、合集水合与资产本地缓存门面。
    pub fn detail(&self) -> crate::services::DetailFacade {
        crate::services::DetailFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 根据正文和仓库上下文生成 README 与章节目录，无需启动数据库或后台任务。
    pub fn prepare_readme(
        markdown: &str,
        owner: &str,
        repo: &str,
        forge_host: &str,
        dark: bool,
    ) -> crate::services::ReadmeDocument {
        crate::services::prepare_readme(markdown, owner, repo, forge_host, dark)
    }

    /// 本地自维护草稿、收录与 Issue 预填门面。
    pub fn custom(&self) -> crate::services::CustomAppsFacade {
        crate::services::CustomAppsFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 安装、下载、卸载、启动与版本管理门面。
    #[cfg(yezi_desktop)]
    pub fn installer(&self) -> crate::services::InstallerFacade {
        crate::services::InstallerFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 客户端二进制自更新（与目录应用更新独立）。
    #[cfg(yezi_desktop)]
    pub fn client_update(&self) -> crate::services::ClientUpdateFacade {
        crate::services::ClientUpdateFacade {
            state: Arc::clone(&self.state),
            tasks: Arc::clone(&self.client_update_tasks),
            channel: self.channel,
            data_dir: self.paths.data_dir.clone(),
            tokio: self.tokio.clone(),
        }
    }

    /// 更新检查与更新规则（跳过/冻结/隐藏）门面。
    #[cfg(yezi_desktop)]
    pub fn updates(&self) -> crate::services::UpdatesFacade {
        crate::services::UpdatesFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 本地应用扫描与导入门面。
    #[cfg(yezi_desktop)]
    pub fn scanner(&self) -> crate::services::ScannerFacade {
        crate::services::ScannerFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 收藏、历史、关注通知、推荐画像与备份导入导出门面。
    pub fn social(&self) -> crate::services::SocialFacade {
        crate::services::SocialFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 开发者主页与 GitHub Star 列表门面。
    pub fn forge(&self) -> crate::services::ForgeFacade {
        crate::services::ForgeFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 广场（Launchpad）清单、讨论脉冲与交互门面。
    pub fn launchpad(&self) -> crate::services::LaunchpadFacade {
        crate::services::LaunchpadFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// GitHub OAuth 登录、Star 与 Follow 门面。
    pub fn oauth(&self) -> crate::services::OAuthFacade {
        crate::services::OAuthFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 图标获取与 L1-L5 轮换门面。
    pub fn icons(&self) -> crate::services::IconsFacade {
        crate::services::IconsFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 趋势榜聚合与 L2 缓存门面。
    pub fn trends(&self) -> crate::services::TrendsFacade {
        crate::services::TrendsFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 应用设置、运行期配置与独立 `ui_prefs` 存储门面。
    pub fn settings(&self) -> crate::services::SettingsFacade {
        crate::services::SettingsFacade {
            #[cfg(yezi_desktop)]
            window_writes: self.window_writes.clone(),
            state: Arc::clone(&self.state),
        }
    }

    /// 镜像切换与代理测速门面。
    pub fn network(&self) -> crate::services::NetworkFacade {
        crate::services::NetworkFacade {
            state: Arc::clone(&self.state),
        }
    }

    /// 深链解析、CLI 参数消费与外链打开门面。
    #[cfg(yezi_desktop)]
    pub fn system(&self) -> crate::services::SystemFacade {
        crate::services::SystemFacade
    }
}

#[cfg(test)]
mod private_tests;

#[cfg(all(test, yezi_desktop))]
mod tests {
    use super::*;
    use crate::events::EventRecorder;

    #[test]
    fn only_existing_symbolic_selection_consults_legacy_toml_once() {
        let db = Database::open_in_memory().unwrap();
        let saved = || {
            saved_download_mirror(&db, || {
                panic!("unrelated settings must not activate legacy TOML")
            })
        };
        assert_eq!(saved(), None);
        db.set_setting("active_mirror", "ghproxy").unwrap();
        let prefix = "https://old.example.org/proxy";
        assert_eq!(
            saved_download_mirror(&db, || prefix).as_deref(),
            Some(prefix)
        );
        assert_eq!(saved().as_deref(), Some(prefix));
        db.set_setting("active_mirror", "direct").unwrap();
        assert_eq!(saved().as_deref(), Some("direct"));
        assert!(!db.migrate_legacy_mirror("ghproxy", prefix).unwrap());
        assert_eq!(saved().as_deref(), Some("direct"));
    }

    #[tokio::test]
    async fn download_mirror_round_trips_sqlite_and_failed_save_keeps_previous_route() {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
            opts.data_dir = Some(dir.path().to_owned());
            opts.init_logger = false;
            opts.background_tasks = false;
            opts.register_protocol = false;
            CoreRuntime::bootstrap(opts).unwrap()
        };
        let check = |rt: &CoreRuntime, stored: Option<&str>, prefix: Option<&str>| {
            assert_eq!(
                rt.state
                    .db()
                    .unwrap()
                    .get_setting("active_mirror")
                    .unwrap()
                    .as_deref(),
                stored
            );
            assert_eq!(
                rt.settings().get_settings().unwrap()["active_mirror"],
                prefix.unwrap_or("direct")
            );
            assert_eq!(
                rt.state
                    .mirror
                    .lock()
                    .unwrap()
                    .active_mirror_prefix()
                    .as_deref(),
                prefix
            );
        };
        let rt = open();
        check(&rt, None, None);
        let url = "https://mirror.example.org/path";
        assert!(rt.network().switch_mirror(url).unwrap());
        check(&rt, Some(url), Some(url));
        drop(rt);
        let rt = open();
        check(&rt, Some(url), Some(url));
        assert!(rt
            .network()
            .switch_mirror("http://bad.example.org")
            .is_err());
        rt.state.db().unwrap().conn().execute_batch("CREATE TEMP TRIGGER deny_mirror BEFORE INSERT ON user_settings WHEN NEW.key = 'active_mirror' BEGIN SELECT RAISE(ABORT, 'denied'); END;").unwrap();
        assert!(rt.network().switch_mirror("direct").is_err());
        check(&rt, Some(url), Some(url));
        drop(rt);
        let rt = open();
        assert!(rt.network().switch_mirror("").unwrap());
        check(&rt, Some("direct"), None);
        drop(rt);
        let rt = open();
        check(&rt, Some("direct"), None);
        let json = r#"{"version":1,"settings":{"active_mirror":"ghproxy"}}"#;
        crate::services::history::import_user_data_inner(&rt.state, json, false).unwrap();
        let legacy = crate::config::legacy_mirror_for_migration();
        check(&rt, Some(legacy), Some(legacy));
        drop(rt);
        check(&open(), Some(legacy), Some(legacy));
    }

    use crate::models::{DownloadProgressPayload, InstalledApp, VersionSource};
    use std::sync::Mutex as StdMutex;
    use std::time::Duration;

    static ENV_LOCK: StdMutex<()> = StdMutex::new(());

    struct EnvVarGuard {
        key: &'static str,
        prev: Option<std::ffi::OsString>,
    }

    impl EnvVarGuard {
        fn set(key: &'static str, val: &OsStr) -> Self {
            let prev = std::env::var_os(key);
            std::env::set_var(key, val);
            Self { key, prev }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            match &self.prev {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }

    fn opts_with_dir(dir: &std::path::Path, background_tasks: bool) -> BootstrapOptions {
        let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        opts.data_dir = Some(dir.to_path_buf());
        opts.background_tasks = background_tasks;
        opts.register_protocol = false;
        opts.init_logger = false;
        opts
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn parallel_bootstraps_in_same_process_are_completely_isolated() {
        use crate::icons::IconLane;
        use crate::models::{AppDetail, ReadmeVariant};
        use reqwest::header::{HeaderMap, HeaderValue};

        const PUBLIC_REPO: &str = "fixture/project";
        const TREND_KEY: &str = "daily||";
        const QUOTA_HOST: &str = "quota.example.test";
        let dir1 = tempfile::tempdir().unwrap();
        let dir2 = tempfile::tempdir().unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let bootstrap = |dir: &std::path::Path| {
            let opts = opts_with_dir(dir, false);
            let barrier = Arc::clone(&barrier);
            tokio::task::spawn_blocking(move || {
                barrier.wait();
                CoreRuntime::bootstrap(opts).unwrap()
            })
        };
        let (rt1, rt2) = tokio::join!(bootstrap(dir1.path()), bootstrap(dir2.path()));
        let (rt1, rt2) = (rt1.unwrap(), rt2.unwrap());
        assert!(dir1.path().join("yezi.db").is_file());
        assert!(dir2.path().join("yezi.db").is_file());
        assert_ne!(rt1.icons().icons_dir(), rt2.icons().icons_dir());
        assert_ne!(rt1.signals.instance_id(), rt2.signals.instance_id());
        assert!(!std::ptr::eq(rt1.signals.net(), rt2.signals.net()));
        assert!(RuntimeSignals::current().is_none());

        let seed = |rt: &CoreRuntime, label: &str| {
            let db = rt.state.db().unwrap();
            db.set_setting("detail_cache_ttl_minutes", "60").unwrap();
            let detail: AppDetail = serde_json::from_value(serde_json::json!({
                "id": PUBLIC_REPO, "name": "project", "owner": "fixture", "repo": "project",
                "icon": "", "icon_bg": "", "description": "",
                "stars": 0, "forks": 0, "license": "MIT", "latest_version": "v1",
                "category": "external", "category_name": "", "is_verified": false,
                "platforms": [], "changelog": "", "readme_markdown": label, "releases": []
            }))
            .unwrap();
            db.save_app_detail(PUBLIC_REPO, &detail).unwrap();
            assert!(db
                .update_detail_readme_variants(
                    PUBLIC_REPO,
                    &[ReadmeVariant {
                        lang: "en-US".into(),
                        path: "README.md".into(),
                        markdown: label.into(),
                        read_at: None
                    }],
                )
                .unwrap());
            let board =
                serde_json::json!({"v": 2, "items": [{"id": PUBLIC_REPO, "stars": label.len()}]});
            db.save_trend_board_cache(TREND_KEY, "daily", &board.to_string())
                .unwrap();
            board
        };
        let trend1 = seed(&rt1, "public first");
        let trend2 = seed(&rt2, "public second");

        assert_eq!(
            rt1.state
                .catalog
                .context
                .icon_lanes
                .advance(IconLane::Search),
            1
        );
        assert_eq!(rt1.icons().lane_generation(IconLane::Search), 1);
        assert_eq!(rt2.icons().lane_generation(IconLane::Search), 0);
        assert_eq!(
            rt2.state
                .catalog
                .context
                .icon_lanes
                .advance(IconLane::Search),
            1
        );

        let mut rec1 = EventRecorder::new(&rt1.events);
        let mut rec2 = EventRecorder::new(&rt2.events);
        rt1.notify_affinity_updated();
        assert!(matches!(
            rec1.recv_timeout(Duration::from_secs(2)).await,
            Some(CoreEvent::AffinityUpdated)
        ));
        assert!(rec2.drain().is_empty());

        // Only opaque local session generations and quota metadata leave
        // these in-memory calls. A barrier holds both task scopes live.
        let scoped = tokio::sync::Barrier::new(2);
        let quota = |remaining| {
            let mut headers = HeaderMap::new();
            headers.insert("x-ratelimit-remaining", HeaderValue::from_static(remaining));
            headers.insert("x-ratelimit-limit", HeaderValue::from_static("10"));
            headers
        };
        tokio::join!(
            rt1.scope(async {
                scoped.wait().await;
                assert_eq!(
                    RuntimeSignals::current().unwrap().instance_id(),
                    rt1.signals.instance_id()
                );
                rt1.notify_rate_limit(QUOTA_HOST, &quota("1"));
            }),
            rt2.scope(async {
                scoped.wait().await;
                assert_eq!(
                    RuntimeSignals::current().unwrap().instance_id(),
                    rt2.signals.instance_id()
                );
                rt2.notify_rate_limit(QUOTA_HOST, &quota("9"));
            })
        );
        let (one, two) = tokio::join!(
            rec1.recv_timeout(Duration::from_secs(2)),
            rec2.recv_timeout(Duration::from_secs(2))
        );
        assert!(
            matches!(one, Some(CoreEvent::QuotaUpdated(q)) if q.host == QUOTA_HOST && q.rate_limit_remaining == Some(1))
        );
        assert!(
            matches!(two, Some(CoreEvent::QuotaUpdated(q)) if q.host == QUOTA_HOST && q.rate_limit_remaining == Some(9))
        );

        let gen1 = rt1.signals.auth_generation();
        let gen2 = rt2.signals.auth_generation();
        rt1.scope(async {
            assert!(crate::check_auth_expired(401, "local session fixture"));
        })
        .await;
        crate::quota_consistency_tests::assert_github_quota_tombstones(
            &mut rec1,
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(
            rec1.recv_timeout(Duration::from_secs(2)).await,
            Some(CoreEvent::OAuthExpired)
        ));
        assert!(!rt1.signals.is_auth_generation(gen1));
        assert!(
            rec1.recv_timeout(Duration::from_millis(250))
                .await
                .is_none(),
            "one live auth transition must not publish a duplicate expiry or quota clear"
        );
        assert!(rt2.signals.is_auth_generation(gen2));
        assert!(rec2.drain().is_empty());

        for (rt, expected) in [(&rt1, 1), (&rt2, 9)] {
            assert!(rt
                .resync_snapshot()
                .host_quotas
                .unwrap()
                .iter()
                .any(|q| q.host == QUOTA_HOST && q.rate_limit_remaining == Some(expected)));
        }
        let (stopped1, stopped2) = tokio::join!(rt1.shutdown(), rt2.shutdown());
        assert!(stopped1 && stopped2);
        // Reopen the real files after both shutdowns: each stable cache and
        // persisted quota mark must belong to the same profile.
        for (dir, markdown, board, expected) in [
            (dir1, "public first", trend1, 1),
            (dir2, "public second", trend2, 9),
        ] {
            let db = Database::open(dir.path().join("yezi.db")).unwrap();
            let detail = db.get_app_detail(PUBLIC_REPO, Some(3600)).unwrap().unwrap();
            assert_eq!(detail.readme_variants.unwrap()[0].markdown, markdown);
            let (actual, _) = db.get_trend_board_cache(TREND_KEY).unwrap().unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&actual).unwrap(),
                board
            );
            assert!(db
                .list_host_quotas()
                .unwrap()
                .iter()
                .any(|q| q.host == QUOTA_HOST && q.rate_limit_remaining == Some(expected)));
        }
    }

    #[tokio::test]
    async fn lagged_subscriber_resync_snapshot_preserves_inflight_and_terminal_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let rt = CoreRuntime::bootstrap(opts_with_dir(dir.path(), false)).unwrap();

        let (_g_live, _rx_live) = rt.state.downloads.register("acme/live");
        rt.state
            .downloads
            .record_progress(&DownloadProgressPayload {
                attempt_id: None,
                task_id: "acme/live".to_string(),
                downloaded_bytes: 400,
                total_bytes: 1000,
                speed_bytes_per_sec: 100,
                state: crate::models::DownloadState::Downloading,
                message: None,
                file_name: Some("live.zip".to_string()),
            });

        let (g_done, _rx_done) = rt.state.downloads.register("acme/done");
        rt.state
            .downloads
            .record_progress(&DownloadProgressPayload {
                attempt_id: None,
                task_id: "acme/done".to_string(),
                downloaded_bytes: 800,
                total_bytes: 800,
                speed_bytes_per_sec: 0,
                state: crate::models::DownloadState::Verified,
                message: Some("verified".to_string()),
                file_name: Some("done.exe".to_string()),
            });
        drop(g_done);

        {
            let db = rt.state.db().unwrap();
            db.update_host_rate_limit("github.com", Some(42), Some(60), Some(1_800_000_000))
                .unwrap();
            crate::oauth::save_oauth_user_snapshot(
                &db,
                &crate::oauth::OAuthUser {
                    login: "octocat".to_string(),
                    avatar_url: "https://example.com/a.png".to_string(),
                    has_list_scope: true,
                    has_org_scope: false,
                    is_expired: false,
                },
            );
            db.save_installed_app(&InstalledApp {
                app_id: "acme/tool".to_string(),
                app_name: "Tool".to_string(),
                version: "v1.0.0".to_string(),
                version_source: VersionSource::Auto,
                installed_at: 100,
                install_method: "portable_zip".to_string(),
                install_scope: None,
                install_path: "C:\\tool".to_string(),
                asset_name: "tool.zip".to_string(),
                asset_sha256: "abc".to_string(),
                uninstall_command: None,
                icon: None,
                icon_bg: None,
            })
            .unwrap();
            db.save_update_check(&crate::db::UpdateCheckRow {
                item: yezi_model::models::UpdateItem {
                    release_target: None,
                    app_id: "acme/tool".to_string(),
                    app_name: "Tool".to_string(),
                    current_version: "v1.0.0".to_string(),
                    latest_version: "v1.1.0".to_string(),
                    changelog: "fix".to_string(),
                    icon: None,
                    icon_bg: None,
                }
                .into(),
                build_changed: None,
                published_at: None,
                has_update: true,
                checked_at: crate::now_secs(),
            })
            .unwrap();
        }

        // 用容量大于 DEFAULT_CAPACITY 的事件流制造真实 RecvError::Lagged
        let mut slow_rx = rt.events.subscribe();
        for _ in 0..=(EventHub::DEFAULT_CAPACITY + 32) {
            rt.events.emit(CoreEvent::AffinityUpdated);
        }
        let err = slow_rx.try_recv().unwrap_err();
        assert!(matches!(
            err,
            tokio::sync::broadcast::error::TryRecvError::Lagged(_)
        ));

        let snap = rt.resync_snapshot();
        assert_eq!(snap.downloads.len(), 2);
        let live = snap
            .downloads
            .iter()
            .find(|d| d.task_id == "acme/live")
            .unwrap();
        assert!(!live.is_terminal());
        assert_eq!(live.downloaded_bytes, 400);

        let done = snap
            .downloads
            .iter()
            .find(|d| d.task_id == "acme/done")
            .unwrap();
        assert!(done.is_terminal());
        assert_eq!(done.state, "verified");

        assert_eq!(snap.cached_updates.as_ref().unwrap().len(), 1);
        assert_eq!(
            snap.cached_updates.as_ref().unwrap()[0].latest_version,
            "v1.1.0"
        );
        assert_eq!(snap.host_quotas.as_ref().unwrap().len(), 1);
        assert_eq!(
            snap.host_quotas.as_ref().unwrap()[0].rate_limit_remaining,
            Some(42)
        );
        assert_eq!(
            snap.oauth_user
                .as_ref()
                .unwrap()
                .as_ref()
                .map(|u| u.login.as_str()),
            Some("octocat")
        );

        let mut partial = snap.clone();
        partial.oauth_user = None;
        rt.read_missing_snapshot_fields(&mut partial);
        assert_eq!(partial.oauth_user.unwrap().unwrap().login, "octocat");
        assert!(Arc::ptr_eq(
            &partial.cached_updates.unwrap()[0],
            &snap.cached_updates.unwrap()[0],
        ));
    }

    #[tokio::test]
    async fn late_old_github_http_401_does_not_revoke_the_new_oauth_login() {
        use tokio::sync::Semaphore;
        let dir = tempfile::tempdir().unwrap();
        let rt = CoreRuntime::bootstrap(opts_with_dir(dir.path(), false)).unwrap();
        let write_session = |token: &str, login: &str| {
            crate::services::oauth::store_oauth_login(
                &rt.state,
                token,
                Some(&crate::oauth::OAuthUser {
                    login: login.to_string(),
                    avatar_url: String::new(),
                    has_list_scope: true,
                    has_org_scope: false,
                    is_expired: false,
                }),
            )
            .unwrap();
        };
        write_session("synthetic-session-a", "alice");
        let requested = Arc::new(Semaphore::new(0));
        let release = Arc::new(Semaphore::new(0));
        let srv = crate::test_support::serve_concurrent({
            let requested = Arc::clone(&requested);
            let release = Arc::clone(&release);
            move |request| {
                let requested = Arc::clone(&requested);
                let release = Arc::clone(&release);
                async move {
                    if request
                        .to_ascii_lowercase()
                        .contains("authorization: bearer synthetic-session-a")
                    {
                        requested.add_permits(1);
                        release.acquire().await.unwrap().forget();
                    }
                    crate::test_support::Reply::status("401 Unauthorized")
                }
            }
        })
        .await;
        let strict = |token| {
            rt.scope(rt.state.catalog.fetch_developer_profile_with_cache(
                "octocat",
                Some(token),
                Default::default(),
                Default::default(),
                Some(&srv.base),
            ))
        };
        let mut recorded = EventRecorder::new(&rt.events);
        let identity_started = Semaphore::new(0);
        let finish_identity = Semaphore::new(0);
        let refresh = crate::services::oauth::get_oauth_user_with(&rt.state, |token| {
            let identity_started = &identity_started;
            let finish_identity = &finish_identity;
            async move {
                assert!(
                    token == "synthetic-session-a",
                    "must fetch the captured identity"
                );
                identity_started.add_permits(1);
                finish_identity.acquire().await.unwrap().forget();
                Err("401 Unauthorized".to_string())
            }
        });
        let (old, identity, ()) = tokio::join!(strict("synthetic-session-a"), refresh, async {
            tokio::time::timeout(Duration::from_secs(3), requested.acquire_many(2))
                .await
                .expect("both old requests must be sent")
                .unwrap()
                .forget();
            identity_started.acquire().await.unwrap().forget();
            write_session("synthetic-session-b", "bob");
            finish_identity.add_permits(1);
            release.add_permits(2);
        });
        let _ = old;
        assert!(identity
            .unwrap()
            .is_some_and(|u| u.login == "bob" && !u.is_expired));
        crate::quota_consistency_tests::assert_github_quota_tombstones(
            &mut recorded,
            Duration::from_secs(2),
        )
        .await;
        assert!(
            recorded
                .recv_timeout(Duration::from_millis(250))
                .await
                .is_none(),
            "a stale 401 must not emit an expiry notification"
        );
        assert!(rt.state.active_github_token().as_deref() == Some("synthetic-session-b"));
        assert!(
            rt.state
                .db()
                .unwrap()
                .get_setting(crate::oauth::SETTING_OAUTH_TOKEN)
                .unwrap()
                .as_deref()
                == Some("synthetic-session-b")
        );
        let (user, has_oauth) = crate::oauth::load_oauth_user_snapshot(&rt.state.db().unwrap());
        assert!(has_oauth);
        assert!(user.is_some_and(|u| u.login == "bob" && !u.is_expired));

        let _ = strict("synthetic-session-b").await;
        crate::quota_consistency_tests::assert_github_quota_tombstones(
            &mut recorded,
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(
            recorded.recv_timeout(Duration::from_secs(2)).await,
            Some(CoreEvent::OAuthExpired)
        ));
        let (user, has_oauth) = crate::oauth::load_oauth_user_snapshot(&rt.state.db().unwrap());
        assert!(!has_oauth);
        assert!(user.is_some_and(|u| u.login == "bob" && u.is_expired));
        assert!(
            recorded
                .recv_timeout(Duration::from_millis(250))
                .await
                .is_none(),
            "one live auth transition must not publish a duplicate expiry or quota clear"
        );
    }

    #[tokio::test]
    async fn queued_401_is_rechecked_after_a_same_token_login() {
        use yezi_net::signals::AuthAttempt;

        let dir = tempfile::tempdir().unwrap();
        let rt = CoreRuntime::bootstrap(opts_with_dir(dir.path(), false)).unwrap();
        let fixture = "synthetic-reused-credential";
        let user = crate::oauth::OAuthUser {
            login: "octocat".into(),
            avatar_url: String::new(),
            has_list_scope: true,
            has_org_scope: true,
            is_expired: false,
        };
        crate::services::oauth::store_oauth_login(&rt.state, fixture, Some(&user)).unwrap();
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::AUTHORIZATION,
            "Bearer synthetic-reused-credential".parse().unwrap(),
        );
        let mut events = EventRecorder::new(&rt.events);
        let attempt = AuthAttempt::for_headers(Some(&rt.state.signals), &headers);
        assert!(attempt.check_401(401, "queued-401-fixture"));
        // On the current-thread runtime no worker can receive this until the
        // first await, after the new generation is already committed.
        crate::services::oauth::store_oauth_login(&rt.state, fixture, Some(&user)).unwrap();
        crate::quota_consistency_tests::assert_github_quota_tombstones(
            &mut events,
            Duration::from_secs(2),
        )
        .await;
        assert!(events
            .recv_timeout(Duration::from_millis(250))
            .await
            .is_none());
        assert!(rt.state.active_github_token().as_deref() == Some(fixture));

        let attempt = AuthAttempt::for_headers(Some(&rt.state.signals), &headers);
        assert!(attempt.check_401(401, "current-401-fixture"));
        crate::quota_consistency_tests::assert_github_quota_tombstones(
            &mut events,
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(
            events.recv_timeout(Duration::from_secs(2)).await,
            Some(CoreEvent::OAuthExpired)
        ));
        assert!(rt.state.active_github_token().is_none());
        assert!(
            events
                .recv_timeout(Duration::from_millis(250))
                .await
                .is_none(),
            "one live auth transition must not publish a duplicate expiry or quota clear"
        );
    }

    #[tokio::test]
    async fn http_401_revokes_oauth_token_before_emitting_oauth_expired() {
        let dir = tempfile::tempdir().unwrap();
        let rt = CoreRuntime::bootstrap(opts_with_dir(dir.path(), false)).unwrap();

        let fixture = "gho_expired_token";
        crate::services::oauth::store_oauth_login(
            &rt.state,
            fixture,
            Some(&crate::oauth::OAuthUser {
                login: "alice".to_string(),
                avatar_url: "https://example.com/alice.png".to_string(),
                has_list_scope: true,
                has_org_scope: false,
                is_expired: false,
            }),
        )
        .unwrap();
        rt.state.signals.notify_rate_limit_event(
            serde_json::from_value(serde_json::json!({
                "host": "github.com", "rate_limit_remaining": 12, "rate_limit_limit": 60,
            }))
            .unwrap(),
        );

        let mut rec = EventRecorder::new(&rt.events);

        // 通过真实本地 HTTP 401 桩响应 + task-local scope 触发 401 链路。
        let srv = crate::test_support::serve(|_| {
            crate::test_support::Reply::status("401 Unauthorized")
                .header("x-ratelimit-remaining", "59")
                .header("x-ratelimit-limit", "60")
        })
        .await;
        let resp = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("{}/user", srv.base))
            .send()
            .await
            .unwrap();
        rt.scope(async {
            let attempt = yezi_net::signals::QuotaAttempt::for_headers(
                None,
                "github.com",
                &reqwest::header::HeaderMap::new(),
            );
            attempt.observe(attempt.order(), resp.status().as_u16(), resp.headers());
            assert!(crate::check_auth_expired(
                resp.status().as_u16(),
                "test-401-order"
            ));
        })
        .await;

        let mut saw_expired = false;
        let mut saw_quota = false;
        let collected = rec.collect_for(Duration::from_millis(500)).await;
        for ev in collected {
            match ev {
                CoreEvent::OAuthExpired => {
                    saw_expired = true;
                    // 收到 OAuthExpired 通知的瞬间，token 必须已被吊销且用户快照已标过期。
                    assert!(
                        rt.state.github_token.lock().unwrap().is_none(),
                        "memory token must be revoked before OAuthExpired"
                    );
                    let db = rt.state.db().unwrap();
                    assert_eq!(
                        db.get_setting(crate::oauth::SETTING_OAUTH_TOKEN).unwrap(),
                        None,
                        "persisted OAuth token must be deleted before OAuthExpired"
                    );
                    let (user, has_tok) = crate::oauth::load_oauth_user_snapshot(&db);
                    assert!(!has_tok);
                    assert!(user.is_some_and(|u| u.is_expired));
                }
                CoreEvent::QuotaUpdated(q) => {
                    saw_quota = true;
                    assert_eq!(
                        q.rate_limit_remaining, None,
                        "401 headers cannot publish stale OAuth quotas"
                    );
                }
                _ => {}
            }
        }
        assert!(saw_expired, "expected CoreEvent::OAuthExpired");
        assert!(saw_quota, "expected session quota invalidation");
        assert!(rt.network().list_host_quotas().unwrap().is_empty());
    }

    #[tokio::test]
    async fn dropping_core_runtime_stops_background_tasks_and_releases_sqlite() {
        let dir = tempfile::tempdir().unwrap();
        let rt = CoreRuntime::bootstrap(opts_with_dir(dir.path(), true)).unwrap();
        let bytes = rt.signals.tasks().max_background_task_bytes();
        assert!(
            (1..16 * 1024).contains(&bytes),
            "largest startup background task uses {bytes} bytes"
        );
        let weak_state = Arc::downgrade(&rt.state);
        let weak_db = Arc::downgrade(&rt.state.db);
        let weak_events = Arc::downgrade(&rt.events);
        drop(rt);

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while weak_db.strong_count() > 0 && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(weak_state.strong_count(), 0, "AppState must be released");
        assert_eq!(
            weak_events.strong_count(),
            0,
            "signal workers must exit and release EventHub"
        );
        assert_eq!(
            weak_db.strong_count(),
            0,
            "SQLite handle must be released after CoreRuntime drop"
        );
    }

    #[tokio::test]
    async fn signals_are_handled_even_without_background_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let rt = CoreRuntime::bootstrap(opts_with_dir(dir.path(), false)).unwrap();
        {
            let db = rt.state.db().unwrap();
            crate::oauth::save_oauth_session(&db, "gho_no_bg", None).unwrap();
        }
        *rt.state.github_token.lock().unwrap() = Some("gho_no_bg".to_string());
        let mut rec = EventRecorder::new(&rt.events);

        rt.notify_auth_expired();
        crate::quota_consistency_tests::assert_github_quota_tombstones(
            &mut rec,
            Duration::from_millis(500),
        )
        .await;
        let ev = rec.recv_timeout(Duration::from_millis(500)).await;
        assert!(matches!(ev, Some(CoreEvent::OAuthExpired)));
        assert!(rt.state.github_token.lock().unwrap().is_none());

        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("x-ratelimit-remaining", "7".parse().unwrap());
        headers.insert("x-ratelimit-limit", "60".parse().unwrap());
        rt.notify_rate_limit("api.github.com", &headers);
        let ev = rec.recv_timeout(Duration::from_millis(500)).await;
        assert!(
            matches!(ev, Some(CoreEvent::QuotaUpdated(q)) if q.rate_limit_remaining == Some(7))
        );
        assert!(
            rec.recv_timeout(Duration::from_millis(250)).await.is_none(),
            "one live auth transition must not publish a duplicate expiry or quota clear"
        );
    }

    #[tokio::test]
    async fn finished_install_is_terminal_and_not_revived_by_resync() {
        let dir = tempfile::tempdir().unwrap();
        let rt = CoreRuntime::bootstrap(opts_with_dir(dir.path(), false)).unwrap();

        for (id, outcome, expected) in [
            ("acme/ok", Ok::<(), crate::AppError>(()), "verified"),
            (
                "acme/bad",
                Err(crate::AppError::new("installer exited 1")),
                "error",
            ),
        ] {
            let (guard, _rx) = rt.state.downloads.register(id);
            rt.state
                .downloads
                .record_progress(&DownloadProgressPayload {
                    attempt_id: None,
                    task_id: id.to_string(),
                    downloaded_bytes: 0,
                    total_bytes: 0,
                    speed_bytes_per_sec: 0,
                    state: crate::models::DownloadState::Installing,
                    message: None,
                    file_name: Some("pkg.exe".to_string()),
                });
            drop(guard);
            crate::services::installer_install::record_install_outcome(
                rt.state.as_ref(),
                id,
                "pkg.exe",
                true,
                &outcome,
            );
            let snap = rt.resync_snapshot();
            let task = snap.downloads.iter().find(|d| d.task_id == id).unwrap();
            assert_eq!(task.state, expected);
            assert!(task.is_terminal(), "{id} must be terminal after install");
        }
    }

    #[tokio::test]
    async fn channel_suffix_and_protocol_registration_follow_channel_policy() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let prev_yezi_dir = std::env::var_os("YEZI_DATA_DIR");
        std::env::remove_var("YEZI_DATA_DIR");

        let cfg = crate::config::get_project_config();
        let opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        assert_eq!(opts.register_protocol, !cfg!(debug_assertions));
        for channel in [ReleaseChannel::Stable, ReleaseChannel::Preview] {
            assert_eq!(
                opts.clone().with_channel(channel).register_protocol,
                opts.register_protocol
            );
            let mut disabled = opts.clone();
            disabled.register_protocol = false;
            assert!(!disabled.with_channel(channel).register_protocol);
        }
        let default_dir = resolve_app_data_dir(&opts);
        let s = default_dir.to_string_lossy();
        if cfg.app.is_preview() {
            assert!(
                s.ends_with("com.yezi.app.preview") || s.ends_with(".com.yezi.app.preview"),
                "preview channel data_dir must end with .preview, got {s}"
            );
        } else {
            assert!(
                s.ends_with("com.yezi.app") || s.ends_with(".com.yezi.app"),
                "stable channel data_dir must not have .preview suffix, got {s}"
            );
        }

        let preview_cfg = AppConfig {
            identifier: "com.yezi.app".to_string(),
            channel: ReleaseChannel::Preview,
        };
        let preview_dir = resolve_platform_app_data_dir(&preview_cfg);
        let preview_s = preview_dir.to_string_lossy();
        assert!(
            preview_s.ends_with("com.yezi.app.preview")
                || preview_s.ends_with(".com.yezi.app.preview"),
            "preview channel data_dir must end with .preview, got {preview_s}"
        );

        let stable_cfg = AppConfig {
            identifier: "com.yezi.app".to_string(),
            channel: ReleaseChannel::Stable,
        };
        let stable_dir = resolve_platform_app_data_dir(&stable_cfg);
        let stable_s = stable_dir.to_string_lossy();
        assert!(
            stable_s.ends_with("com.yezi.app") || stable_s.ends_with(".com.yezi.app"),
            "stable channel data_dir must not have .preview suffix, got {stable_s}"
        );

        let dir = tempfile::tempdir().unwrap();
        let mut custom_opts = opts_with_dir(dir.path(), false);
        custom_opts.cache_dir = Some(dir.path().join("sandbox-cache"));
        let rt = CoreRuntime::bootstrap(custom_opts).unwrap();
        assert_eq!(rt.channel, cfg.app.channel);
        assert_eq!(rt.paths.cache_dir, dir.path().join("sandbox-cache"));
        assert_eq!(rt.state.cache_dir(), dir.path().join("sandbox-cache"));

        // 壳层通过 BootstrapOptions::with_channel(ReleaseChannel::Preview) 可独立注入预览通道，不改内置 config/yezi.toml。
        let preview_opts = BootstrapOptions::new(tokio::runtime::Handle::current())
            .with_channel(ReleaseChannel::Preview);
        let preview_resolved = resolve_app_data_dir(&preview_opts)
            .to_string_lossy()
            .into_owned();
        assert!(
            preview_resolved.ends_with("com.yezi.app.preview")
                || preview_resolved.ends_with(".com.yezi.app.preview"),
            "with_channel(Preview) must resolve to .preview data_dir, got {preview_resolved}"
        );
        let preview_dir_tmp = tempfile::tempdir().unwrap();
        let mut preview_rt_opts =
            opts_with_dir(preview_dir_tmp.path(), false).with_channel(ReleaseChannel::Preview);
        preview_rt_opts.register_protocol = true; // 隔离数据目录仍跳过协议注册。
        let preview_rt = CoreRuntime::bootstrap(preview_rt_opts).unwrap();
        assert_eq!(preview_rt.channel, ReleaseChannel::Preview);
        assert!(!preview_rt.protocol_registered());

        if let Some(v) = prev_yezi_dir {
            std::env::set_var("YEZI_DATA_DIR", v);
        }
    }

    #[tokio::test]
    async fn yezi_data_dir_env_override_and_explicit_option_precedence() {
        let _lock = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let override_dir = tempfile::tempdir().unwrap();
        let _guard = EnvVarGuard::set("YEZI_DATA_DIR", override_dir.path().as_os_str());

        let mut env_opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        env_opts.background_tasks = false;
        env_opts.register_protocol = false;
        env_opts.init_logger = false;
        assert_eq!(resolve_app_data_dir(&env_opts), override_dir.path());

        let rt_env = CoreRuntime::bootstrap(env_opts).unwrap();
        assert_eq!(rt_env.paths.data_dir, override_dir.path());
        assert_eq!(rt_env.paths.log_dir, override_dir.path().join("logs"));
        assert!(override_dir.path().join("yezi.db").is_file());

        // BootstrapOptions.data_dir 优先级高于 YEZI_DATA_DIR。
        let explicit_dir = tempfile::tempdir().unwrap();
        let explicit_opts = opts_with_dir(explicit_dir.path(), false);
        assert_eq!(resolve_app_data_dir(&explicit_opts), explicit_dir.path());
    }

    #[tokio::test]
    async fn strict_errors_returns_bootstrap_error_instead_of_panicking() {
        // 用已存在的普通文件作为 data_dir，使 <file>/yezi.db 必然无法打开，验证 strict_errors 返回 Err。
        let dir = tempfile::tempdir().unwrap();
        let blocker_file = dir.path().join("not-a-dir");
        std::fs::write(&blocker_file, b"file").unwrap();

        let opts = opts_with_dir(&blocker_file, false);
        let err = CoreRuntime::bootstrap(opts)
            .err()
            .expect("strict_errors=true must return Err when db open fails");
        assert!(matches!(err, BootstrapError::DatabaseOpen { .. }));
    }

    #[tokio::test]
    async fn external_logger_uses_prepared_paths_without_a_second_prune() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = opts_with_dir(dir.path(), false);
        let logs = dir.path().join("external-logs");
        let cache = dir.path().join("external-cache");
        opts.log_dir = Some(logs.clone());
        opts.cache_dir = Some(cache.clone());
        std::fs::create_dir_all(&logs).unwrap();
        let stale = logs.join("old.log");
        let write_expired = || {
            let old = std::time::SystemTime::now() - std::time::Duration::from_secs(20 * 24 * 3600);
            std::fs::File::create(&stale)
                .unwrap()
                .set_modified(old)
                .unwrap();
        };
        write_expired();
        let mut prepared = CoreRuntime::prepare(opts);
        assert_eq!(prepared.data_dir(), dir.path());
        assert!(
            stale.exists(),
            "forwarding a second instance must not prune logs"
        );
        assert_eq!(prepared.prepare_logging(), logs);
        assert!(prepared.source == DirectorySource::Override);
        assert!(!stale.exists());
        assert!(!dir.path().join("yezi.db").exists());
        assert!(!dir.path().join("yezi.toml").exists());

        // 外部插件在此期间接管日志目录。
        write_expired();
        let rt = CoreRuntime::bootstrap_prepared(prepared).unwrap();
        assert!(stale.exists());
        assert_eq!(rt.paths.log_dir, logs);
        assert_eq!(rt.paths.cache_dir, cache);
        assert_eq!(rt.paths.data_dir, dir.path());
    }

    #[tokio::test]
    async fn bootstrap_resolves_log_dir_and_prunes_stale_logs_in_step_one() {
        let default_opts = BootstrapOptions::new(tokio::runtime::Handle::current());
        let app = &crate::config::get_project_config().app;
        let mut empty_opts = default_opts.clone();
        empty_opts.data_dir = Some(PathBuf::new());
        empty_opts.log_dir = Some(PathBuf::new());
        let (from_env, use_default_data) =
            resolve_paths(&empty_opts, app, Some(OsStr::new(" sandbox ")));
        assert!(!use_default_data);
        assert_eq!(from_env.log_dir, PathBuf::from("sandbox").join("logs"));
        assert_eq!(from_env.cache_dir, PathBuf::from("sandbox").join("cache"));
        assert!(resolve_paths(&empty_opts, app, Some(OsStr::new(" "))).1);
        let (resolved_default, use_default_data) = resolve_paths(&default_opts, app, None);
        assert!(use_default_data);
        assert_eq!(
            resolved_default.log_dir,
            z_log::resolve_default_log_dir(&app.effective_identifier())
        );

        let dir = tempfile::tempdir().unwrap();
        let log_dir = dir.path().join("logs");
        std::fs::create_dir_all(&log_dir).unwrap();
        let stale_log = log_dir.join("stale.log");
        std::fs::write(&stale_log, b"stale").unwrap();
        let old_time =
            std::time::SystemTime::now() - std::time::Duration::from_secs(20 * 24 * 3600);
        let f = std::fs::File::options()
            .write(true)
            .open(&stale_log)
            .unwrap();
        f.set_modified(old_time).unwrap();
        drop(f);

        let fresh_log = log_dir.join("fresh.log");
        std::fs::write(&fresh_log, b"fresh").unwrap();

        let rt = CoreRuntime::bootstrap(opts_with_dir(dir.path(), false)).unwrap();
        assert_eq!(z_log::log_dir(&rt.paths), log_dir);
        assert!(
            !stale_log.exists(),
            "bootstrap step 1 must prune expired logs"
        );
        assert!(fresh_log.exists(), "fresh logs must remain");
    }

    #[test]
    fn linux_platform_data_dir_prefers_xdg_config_home_and_falls_back_to_dot_config() {
        assert_eq!(
            resolve_platform_app_data_dir_for_os(
                "linux",
                "com.yezi.app.preview",
                None,
                Some("/tmp/yezi-xdg-cfg"),
                Some("/home/alice"),
                None,
            ),
            PathBuf::from("/tmp/yezi-xdg-cfg/com.yezi.app.preview")
        );
        assert_eq!(
            resolve_platform_app_data_dir_for_os(
                "linux",
                "com.yezi.app.preview",
                None,
                Some("  "),
                Some("/home/alice"),
                None,
            ),
            PathBuf::from("/home/alice/.config/com.yezi.app.preview")
        );
    }

    #[tokio::test]
    async fn bootstrap_without_background_tasks_keeps_leftover_dynamic_assets() {
        let dir = tempfile::tempdir().unwrap();
        let custom_cache = dir.path().join("sandbox-cache");
        let dynamic_dir = custom_cache.join("assets-dynamic");
        std::fs::create_dir_all(&dynamic_dir).unwrap();
        let leftover = dynamic_dir.join("stale_badge.svg");
        std::fs::write(&leftover, b"<svg/>").unwrap();

        let mut opts = opts_with_dir(dir.path(), false);
        opts.cache_dir = Some(custom_cache.clone());
        let rt = CoreRuntime::bootstrap(opts).unwrap();
        assert_eq!(rt.state.cache_dir(), custom_cache);
        assert_eq!(std::fs::read(&leftover).unwrap(), b"<svg/>");
    }
}

#[cfg(all(test, yezi_desktop))]
#[tokio::test]
async fn issue34_shutdown_cancels_reads_drains_real_sqlite_and_tracks_running_blocking_work() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(tokio::runtime::Handle::current());
    opts.data_dir = Some(dir.path().into());
    opts.background_tasks = false;
    opts.init_logger = false;
    opts.register_protocol = false;
    let runtime = CoreRuntime::bootstrap(opts).unwrap();
    runtime
        .state
        .db()
        .unwrap()
        .set_setting(crate::oauth::SETTING_OAUTH_TOKEN, "fixture-oauth")
        .unwrap();
    runtime.signals.replace_oauth_session(Some("fixture-oauth"));
    let before_oauth = runtime.signals.auth_generation();
    let task_state = runtime.signals.tasks().clone();
    let signals = runtime.signals.clone();
    let db_weak = Arc::downgrade(&runtime.state.db);
    let (read_started, read_ready) = tokio::sync::oneshot::channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    struct Acknowledge(Arc<AtomicBool>);
    impl Drop for Acknowledge {
        fn drop(&mut self) {
            self.0.store(true, SeqCst);
        }
    }
    assert!(signals.spawn_managed(&runtime.tokio, {
        let cancelled = cancelled.clone();
        async move {
            let _drop = Acknowledge(cancelled);
            read_started.send(()).unwrap();
            std::future::pending().await
        }
    }));
    read_ready.await.unwrap();

    let (prune_started, prune_ready) = tokio::sync::oneshot::channel();
    let (release_prune, prune_wait) = std::sync::mpsc::channel();
    let guard = task_state.try_icon_prune().unwrap();
    let prune = task_state
        .spawn_blocking_background(&runtime.tokio, move || {
            let _guard = guard;
            prune_started.send(()).unwrap();
            prune_wait.recv_timeout(Duration::from_secs(3)).unwrap();
        })
        .unwrap();
    prune_ready.await.unwrap();
    assert!(task_state.try_icon_prune().is_none());

    let (write_started, write_ready) = tokio::sync::oneshot::channel();
    let (release_write, write_wait) = std::sync::mpsc::channel();
    let receipt = tokio::spawn({
        let runtime = runtime.clone();
        let settings = runtime.settings();
        let signals = signals.clone();
        async move {
            runtime
                .durable_blocking(move || {
                    write_started.send(()).unwrap();
                    write_wait.recv_timeout(Duration::from_secs(3)).unwrap();
                    settings.ui_prefs_set("ui.trends.opts", r#"{"board":"weekly"}"#)?;
                    signals.notify_rate_limit_event(models::HostQuotaEvent {
                        resource: Default::default(),
                        host: "fixture.invalid".into(),
                        rate_limit_remaining: Some(23),
                        rate_limit_limit: Some(60),
                        revision: 0,
                        rate_limit_reset: Some(90),
                    });
                    signals.notify_auth_expired();
                    Ok(())
                })
                .await
        }
    });
    write_ready.await.unwrap();
    receipt.abort();
    assert!(receipt.await.unwrap_err().is_cancelled());
    runtime.settings().save_window_size("946x702").unwrap();

    assert!(!runtime.shutdown_within(Duration::from_millis(25)).await);
    assert!(cancelled.load(SeqCst));
    assert!(runtime.has_durable_work());
    assert!(!task_state.is_empty());
    assert!(runtime.admit_durable().is_err());
    assert!(!signals.spawn_managed(&runtime.tokio, async {}));
    release_write.send(()).unwrap();
    // Completing the write alone must not misreport a still-running prune.
    task_state.wait_for_durable_work().await;
    assert!(!runtime.shutdown_within(Duration::from_millis(25)).await);
    release_prune.send(()).unwrap();
    prune.await.unwrap().unwrap();
    assert!(runtime.shutdown().await);
    assert!(task_state.is_empty());
    assert!(signals.auth_generation() > before_oauth);
    drop(runtime);
    assert!(
        db_weak.upgrade().is_none(),
        "the surviving sender cannot pin SQLite"
    );

    let db = Database::open(dir.path().join("yezi.db")).unwrap();
    assert_eq!(
        db.get_ui_pref("ui.trends.opts").unwrap().as_deref(),
        Some(r#"{"board":"weekly"}"#)
    );
    assert_eq!(
        db.get_setting(crate::window_size::SAVED_SIZE_KEY)
            .unwrap()
            .as_deref(),
        Some("946x702")
    );
    assert_eq!(
        db.get_setting(crate::oauth::SETTING_OAUTH_TOKEN).unwrap(),
        None
    );
    assert_eq!(
        db.list_host_quotas()
            .unwrap()
            .iter()
            .find(|q| q.host == "fixture.invalid")
            .unwrap()
            .rate_limit_remaining,
        Some(23)
    );
    println!("YEZI34_SHUTDOWN timed_out_while_held=true cancelled_read=1 final_empty=true reopened_preference_window_quota_and_revocation=true");
}
