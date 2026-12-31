//! 统一日志模块：按 14 天 / 25MB / 单文件 5MB 滚动写入 LogDir（dev 模式附加 Stdout）。

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// 活动日志文件名。
pub const ACTIVE_LOG_FILE_NAME: &str = "yezi.log";
/// 默认降噪为 `Warn` 的第三方日志 target 前缀。
pub const NOISY_TARGETS: [&str; 9] = [
    "reqwest",
    "hyper",
    "h2",
    "rustls",
    "gpui",
    "blade",
    "wgpu",
    "naga",
    "cosmic_text",
];

static LOGGER_INITIALIZED: AtomicBool = AtomicBool::new(false);

/// 独立日志初始化错误。
#[derive(Debug, thiserror::Error)]
pub enum LogInitError {
    #[error("logger already initialized")]
    AlreadyInitialized,
    #[error("failed to initialize log path '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug)]
struct LoggerInner {
    log_dir: PathBuf,
    active_path: PathBuf,
    file: Option<std::fs::File>,
    current_bytes: u64,
    max_single_file_bytes: u64,
    rotation_keep_count: usize,
}

/// 独立日志器生命周期守卫：持有落盘状态并在释放时刷新缓冲。
#[derive(Debug)]
pub struct LoggerGuard {
    inner: Arc<Mutex<LoggerInner>>,
    _private_logger: Option<Arc<StandaloneLogger>>,
}

impl LoggerGuard {
    /// 立即刷新当前活动日志文件。
    pub fn flush(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(ref mut file) = guard.file {
                let _ = file.flush();
            }
        }
    }
}

impl Drop for LoggerGuard {
    fn drop(&mut self) {
        self.flush();
    }
}

#[derive(Debug)]
struct StandaloneLogger {
    level: log::LevelFilter,
    inner: Arc<Mutex<LoggerInner>>,
    stdout_in_debug: bool,
}

fn is_noisy_target(target: &str) -> bool {
    NOISY_TARGETS.iter().any(|prefix| {
        target == *prefix
            || target.strip_prefix(prefix).is_some_and(|rest| {
                rest.starts_with("::") || rest.starts_with('_') || rest.starts_with('-')
            })
    })
}

fn format_record_line(level: log::Level, target: &str, message: &str) -> String {
    let format = time::macros::format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    let ts = now.format(&format).unwrap_or_default();
    let clean = redact(message);
    let tag = domain_tag(target);
    format!("[{}][{}][{}] {}", ts, short_level(level), tag, clean)
}

fn rotate_locked(inner: &mut LoggerInner) {
    if let Some(mut file) = inner.file.take() {
        let _ = file.flush();
        drop(file);
    }

    let keep_count = inner.rotation_keep_count.max(1);
    if let Ok(entries) = std::fs::read_dir(&inner.log_dir) {
        let prefix = format!("{}.", ACTIVE_LOG_FILE_NAME);
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if let Some(idx_str) = name.strip_prefix(&prefix) {
                if let Ok(idx) = idx_str.parse::<usize>() {
                    if idx >= keep_count {
                        let _ = std::fs::remove_file(entry.path());
                    }
                }
            }
        }
    }

    for i in (1..keep_count).rev() {
        let src = inner
            .log_dir
            .join(format!("{}.{}", ACTIVE_LOG_FILE_NAME, i));
        let dst = inner
            .log_dir
            .join(format!("{}.{}", ACTIVE_LOG_FILE_NAME, i + 1));
        if src.is_file() {
            let _ = std::fs::rename(&src, &dst);
        }
    }

    // 仅在当前日志已成功归档（或不存在）时才截断；归档失败（如 Windows 共享锁）则续写原文件，
    // 计数归零以便写满下一切片后再尝试轮转，不丢失未归档内容。
    let archived = if inner.active_path.is_file() {
        let first_archive = inner.log_dir.join(format!("{}.1", ACTIVE_LOG_FILE_NAME));
        std::fs::rename(&inner.active_path, &first_archive).is_ok()
    } else {
        true
    };

    let mut opts = std::fs::OpenOptions::new();
    opts.create(true);
    if archived {
        opts.write(true).truncate(true);
    } else {
        opts.append(true);
    }
    // 打开失败时 `inner.file` 保持 `None`，由 `ensure_file_locked` 在后续写入时重试。
    if let Ok(file) = opts.open(&inner.active_path) {
        inner.file = Some(file);
    }
    inner.current_bytes = 0;
}

/// 文件句柄缺失（轮转后重开失败）时按追加模式重试打开，保证日志不会永久停写。
fn ensure_file_locked(inner: &mut LoggerInner) {
    if inner.file.is_some() {
        return;
    }
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&inner.active_path)
    {
        inner.current_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
        inner.file = Some(file);
    }
}

impl StandaloneLogger {
    fn new_with_limits(
        log_dir: &Path,
        level: log::LevelFilter,
        max_single_file_bytes: u64,
        rotation_keep_count: usize,
        stdout_in_debug: bool,
    ) -> Result<(Self, LoggerGuard), LogInitError> {
        std::fs::create_dir_all(log_dir).map_err(|source| LogInitError::Io {
            path: log_dir.to_path_buf(),
            source,
        })?;
        let active_path = log_dir.join(ACTIVE_LOG_FILE_NAME);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&active_path)
            .map_err(|source| LogInitError::Io {
                path: active_path.clone(),
                source,
            })?;
        let current_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
        let inner = Arc::new(Mutex::new(LoggerInner {
            log_dir: log_dir.to_path_buf(),
            active_path,
            file: Some(file),
            current_bytes,
            max_single_file_bytes: max_single_file_bytes.max(1),
            rotation_keep_count: rotation_keep_count.max(1),
        }));
        let guard = LoggerGuard {
            _private_logger: None,
            inner: Arc::clone(&inner),
        };
        Ok((
            Self {
                level,
                inner,
                stdout_in_debug,
            },
            guard,
        ))
    }

    fn write_formatted(&self, level: log::Level, target: &str, message: &str) {
        let formatted = format_record_line(level, target, message);
        if self.stdout_in_debug {
            let _ = writeln!(std::io::stdout(), "{}", formatted);
        }
        if let Ok(mut guard) = self.inner.lock() {
            let payload_len = (formatted.len() + 1) as u64;
            if guard.current_bytes > 0
                && guard.current_bytes.saturating_add(payload_len) > guard.max_single_file_bytes
            {
                rotate_locked(&mut guard);
            }
            ensure_file_locked(&mut guard);
            if let Some(ref mut file) = guard.file {
                if writeln!(file, "{}", formatted).is_ok() {
                    guard.current_bytes = guard.current_bytes.saturating_add(payload_len);
                }
            }
        }
    }
}

impl log::Log for StandaloneLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        let effective = if is_noisy_target(metadata.target()) {
            self.level.min(log::LevelFilter::Warn)
        } else {
            self.level
        };
        metadata.level() <= effective
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let msg = record.args().to_string();
        self.write_formatted(record.level(), record.target(), &msg);
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(ref mut file) = guard.file {
                let _ = file.flush();
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn resolve_default_log_dir_for_os(
    os: &str,
    identifier: &str,
    app_data: Option<&str>,
    xdg_config_home: Option<&str>,
    home: Option<&str>,
    user_profile: Option<&str>,
) -> PathBuf {
    crate::app_dirs::resolve_platform_log_dir_for_os(
        os,
        identifier,
        crate::app_dirs::PlatformEnv {
            app_data: app_data.map(std::ffi::OsStr::new),
            xdg_config_home: xdg_config_home.map(std::ffi::OsStr::new),
            home: home.map(std::ffi::OsStr::new),
            user_profile: user_profile.map(std::ffi::OsStr::new),
            ..Default::default()
        },
    )
}

/// 按应用标识解析平台默认日志目录（与 Tauri 稳定版配置目录布局一致，统一放在 `<配置目录>/logs`）：
/// - Windows：`%APPDATA%\<id>\logs`
/// - macOS：`~/Library/Application Support/<id>/logs`
/// - Linux：`$XDG_CONFIG_HOME/<id>/logs` 或 `~/.config/<id>/logs`
///
/// 传入空串时回退当前配置通道标识（`preview` 为 `com.yezi.app.preview`）。
pub fn resolve_default_log_dir(identifier: &str) -> PathBuf {
    let env = crate::app_dirs::OwnedPlatformEnv::from_process();
    crate::app_dirs::resolve_platform_log_dir_for_os(std::env::consts::OS, identifier, env.as_ref())
}

/// 初始化独立滚动日志器并注册为全局 `log` 后端。
/// 重复初始化返回 `Err(LogInitError::AlreadyInitialized)`，不 panic。
pub fn init_standalone(log_dir: &Path) -> Result<LoggerGuard, LogInitError> {
    init_standalone_with_level(log_dir, standalone_level())
}

fn standalone_level() -> log::LevelFilter {
    let default_level = if cfg!(debug_assertions) {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    };
    resolve_level(default_level)
}

fn init_standalone_with_level(
    log_dir: &Path,
    level: log::LevelFilter,
) -> Result<LoggerGuard, LogInitError> {
    if LOGGER_INITIALIZED.load(Ordering::Acquire) {
        return Err(LogInitError::AlreadyInitialized);
    }

    let (logger, guard) = open_logger(log_dir, level)?;
    match log::set_boxed_logger(Box::new(logger)) {
        Ok(()) => {
            LOGGER_INITIALIZED.store(true, Ordering::Release);
            log::set_max_level(level);
            Ok(guard)
        }
        Err(_) => Err(LogInitError::AlreadyInitialized),
    }
}

fn open_logger(
    log_dir: &Path,
    level: log::LevelFilter,
) -> Result<(StandaloneLogger, LoggerGuard), LogInitError> {
    let logging = &crate::config::get_project_config().logging;
    let max_single_file_bytes = logging
        .max_single_file_mb
        .max(1)
        .saturating_mul(1024 * 1024);
    let rotation_keep_count = logging.rotation_keep_count.max(1);
    StandaloneLogger::new_with_limits(
        log_dir,
        level,
        max_single_file_bytes,
        rotation_keep_count,
        // dev 构建或 `YEZI_LOG=debug`（含 release）均同时输出 Stdout（docs/guides/logging.md §2）。
        cfg!(debug_assertions) || level >= log::LevelFilter::Debug,
    )
}

// log 的进程入口只能注册一次。私有目录的文件由运行时持有，退出或引导失败后解除绑定。
struct PrivateLogger(Mutex<std::sync::Weak<StandaloneLogger>>);

impl PrivateLogger {
    fn active(&self) -> Option<Arc<StandaloneLogger>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).upgrade()
    }
}

impl log::Log for PrivateLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        self.active().is_some_and(|logger| logger.enabled(metadata))
    }

    fn log(&self, record: &log::Record<'_>) {
        if let Some(logger) = self.active() {
            logger.log(record);
        }
    }

    fn flush(&self) {
        if let Some(logger) = self.active() {
            logger.flush();
        }
    }
}

/// 同一时刻只允许一个私有日志目标，避免不同沙盒之间串写。
pub fn init_private(log_dir: &Path) -> Result<LoggerGuard, LogInitError> {
    static LOGGER: PrivateLogger = PrivateLogger(Mutex::new(std::sync::Weak::new()));
    static REGISTERED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if LOGGER.active().is_some() {
        return Err(LogInitError::AlreadyInitialized);
    }
    let level = standalone_level();
    let (logger, mut guard) = open_logger(log_dir, level)?;
    let mut target = LOGGER.0.lock().unwrap_or_else(|e| e.into_inner());
    if target.upgrade().is_some() || !REGISTERED.get_or_init(|| log::set_logger(&LOGGER).is_ok()) {
        return Err(LogInitError::AlreadyInitialized);
    }
    let logger = Arc::new(logger);
    *target = Arc::downgrade(&logger);
    guard._private_logger = Some(logger);
    log::set_max_level(level);
    Ok(guard)
}

/// 返回运行时日志目录并确保目录存在。
pub fn log_dir(paths: &crate::RuntimePaths) -> PathBuf {
    let _ = std::fs::create_dir_all(&paths.log_dir);
    paths.log_dir.clone()
}

/// 日志保留天数。
pub const KEEP_DAYS: u64 = 14;
/// 日志总大小上限（25MB）。
pub const MAX_TOTAL_BYTES: u64 = 25 * 1024 * 1024;

/// 单个日志切片大小上限（5MB），防止默认 40KB 到限后直接清空文件。
pub const MAX_SINGLE_FILE_BYTES: u128 = 5 * 1024 * 1024;
/// 保留的已归档日志切片数量上限。
pub const ROTATION_KEEP_COUNT: usize = 5;

/// 级别短标签（等宽 3 字符，方便对齐扫读）。
pub fn short_level(level: log::Level) -> &'static str {
    match level {
        log::Level::Error => "ERR",
        log::Level::Warn => "WRN",
        log::Level::Info => "INF",
        log::Level::Debug => "DBG",
        log::Level::Trace => "TRC",
    }
}

/// 将 Rust 模块路径统一映射为紧凑领域标签（规范标签见 docs/guides/logging.md §3）。
pub fn domain_tag(target: &str) -> &str {
    const CRATE_PREFIXES: &[&str] = &[
        "yezi_core::",
        "yezi_gpui::",
        "yezi_lib::",
        "yezi_net::",
        "yezi_catalog::",
        "yezi_desktop::",
        "yezi_db::",
        "yezi_recommend::",
        "yezi_scanner::",
        "yezi_assets::",
        "yezi_model::",
        "yezi::",
    ];
    let stripped = CRATE_PREFIXES
        .iter()
        .find_map(|p| target.strip_prefix(p))
        .unwrap_or(target);

    match stripped {
        // `i18n` / `yezi` / `single_instance` / `deeplink_router` 为 GPUI 壳层非规范目标，兜底归入 `app`。
        "app" | "z_log" | "config" | "schema" | "db::schema" | "lib" | "" | "yezi" | "i18n"
        | "single_instance" | "deeplink_router" | "deeplink" | "services::history"
        | "services::system" | "window_size" => "app",
        "catalog"
        | "services::catalog_sync"
        | "services::catalog_custom"
        | "github::catalog_service"
        | "custom_apps"
        | "db::custom_apps" => "catalog",
        "launchpad" | "services::launchpad" | "db::launchpad" | "github::discussions" => {
            "launchpad"
        }
        "search" | "services::catalog_search" | "github::search" => "search",
        "detail"
        | "services::catalog_detail"
        | "github::detail_fetch"
        | "github::readme_fetch"
        | "github::release_fetch"
        | "github::developer_profile"
        | "github::developer_starred"
        | "github::http" => "detail",
        "trends" => "trends",
        "download"
        | "services::installer_download"
        | "installer::download"
        | "installer::downloader_http"
        | "installer::downloader_progress" => "download",
        "installer"
        | "services::installer_install"
        | "services::installer_uninstall"
        | "services::installer_query"
        | "release_assets" => "installer",
        "updater" | "services::updates_check" => "updater",
        "self_update" => "self_update",
        "scanner" | "services::scanner" => "scanner",
        "oauth" | "services::oauth" => "oauth",
        "network" | "services::network" | "mirror" => "network",
        "ui" => "ui",
        other => {
            if other.starts_with("self_update::") {
                "self_update"
            } else if other.starts_with("forge::") {
                "detail"
            } else if other.starts_with("installer::") || other.starts_with("release_assets::") {
                "installer"
            } else if other.starts_with("oauth::") {
                "oauth"
            } else if other.starts_with("proxy::") {
                "network"
            } else if other.starts_with("icons::") {
                "detail"
            } else if other.starts_with("trends::") {
                "trends"
            } else if other.starts_with("launchpad::") {
                "launchpad"
            } else if other.starts_with("views::")
                || other.starts_with("components::")
                || other.starts_with("modals::")
                || other.starts_with("shell::")
            {
                "ui"
            } else {
                other.rsplit("::").next().unwrap_or(other)
            }
        }
    }
}

/// 运行时是否处于诊断模式（Dev 默认 Debug，或 Release 通过 `YEZI_LOG=debug` 开启）。
pub fn is_dev_mode() -> bool {
    log::log_enabled!(log::Level::Debug)
}

/// 会话 ID：进程级 `OnceLock` 生成一次，仅用于启动横幅。
static SESSION_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static TRACE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// 进程级会话 ID：首次调用生成并冻结，后续调用返回同一值。
pub fn new_session_id() -> String {
    SESSION_ID
        .get_or_init(|| {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            format!("s{:x}{:08x}", std::process::id(), nanos & 0xffff_ffff)
        })
        .clone()
}

/// 生成跨 `await` 显式传递的 6 位短链路 ID（无 TLS 串台风险）。
pub fn new_trace_id() -> String {
    use std::sync::atomic::Ordering;
    let n = TRACE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    format!("{:02x}{:04x}", (nanos ^ n) & 0xff, n & 0xffff)
}

/// 宽事件单行构建器：一个业务操作只输出 1 行，Dev 模式在同行末尾追加诊断上下文。
pub struct WideEvent {
    tag: &'static str,
    action: String,
    started: Option<std::time::Instant>,
    core: Vec<(&'static str, String)>,
    dev: Vec<(&'static str, String)>,
    steps: Vec<String>,
    dev_enabled: bool,
}

impl WideEvent {
    pub fn new(tag: &'static str, action: impl Into<String>) -> Self {
        Self {
            tag,
            action: action.into(),
            started: None,
            core: Vec::new(),
            dev: Vec::new(),
            steps: Vec::new(),
            dev_enabled: is_dev_mode(),
        }
    }

    pub fn with_started(mut self, started: std::time::Instant) -> Self {
        self.started = Some(started);
        self
    }

    pub fn field(&mut self, k: &'static str, v: impl std::fmt::Display) -> &mut Self {
        self.core
            .push((k, crate::log_support::format_kv_value(&v.to_string())));
        self
    }

    pub fn field_opt<V: std::fmt::Display>(&mut self, k: &'static str, v: Option<V>) -> &mut Self {
        if let Some(val) = v {
            self.field(k, val);
        }
        self
    }

    pub fn dev(&mut self, k: &'static str, v: impl std::fmt::Display) -> &mut Self {
        if self.dev_enabled {
            self.dev
                .push((k, crate::log_support::format_kv_value(&v.to_string())));
        }
        self
    }

    pub fn dev_opt<V: std::fmt::Display>(&mut self, k: &'static str, v: Option<V>) -> &mut Self {
        if self.dev_enabled {
            if let Some(val) = v {
                self.dev(k, val);
            }
        }
        self
    }

    pub fn dev_url(&mut self, k: &'static str, raw_url: &str) -> &mut Self {
        if self.dev_enabled {
            let safe = crate::log_support::sanitize_url(raw_url);
            self.dev
                .push((k, format!("'{}'", safe.replace('\'', "\""))));
        }
        self
    }

    pub fn step(&mut self, s: impl Into<String>) -> &mut Self {
        if self.dev_enabled {
            let item = s.into();
            if !item.trim().is_empty() {
                self.steps.push(item);
            }
        }
        self
    }

    pub fn build_line(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(2 + self.core.len() + self.dev.len() + 2);
        parts.push(self.action.clone());
        for (k, v) in &self.core {
            parts.push(format!("{}={}", k, v));
        }
        if let Some(started) = self.started {
            parts.push(format!("ms={}", started.elapsed().as_millis()));
        }
        if self.dev_enabled {
            for (k, v) in &self.dev {
                parts.push(format!("{}={}", k, v));
            }
            if !self.steps.is_empty() {
                parts.push(format!("steps={}", self.steps.join(",")));
            }
        }
        parts.join(" ")
    }

    pub fn emit(self, level: log::Level) {
        let line = self.build_line();
        log::log!(target: self.tag, level, "{}", line);
    }

    pub fn info(self) {
        self.emit(log::Level::Info);
    }

    pub fn warn(self) {
        self.emit(log::Level::Warn);
    }

    pub fn error(self) {
        self.emit(log::Level::Error);
    }
}

/// 启动横幅上下文（在 `init_standalone` 之后的 `CoreRuntime::bootstrap` 中打印）。
pub struct StartupBanner<'a> {
    pub config_source: &'a str,
    pub proxy: &'a str,
    pub mirror: &'a str,
    pub strict_errors: bool,
    pub db_mode: &'a str,
}

/// 日志级别覆盖：`YEZI_LOG` 优先，`RUST_LOG` 兜底，均缺失时用编译期默认。
/// 解析大小写不敏感，接受 `debug` 与 `crate=debug` 形态；非法值回退默认。
pub fn parse_level_str(s: &str) -> Option<log::LevelFilter> {
    let lower = s.trim().to_lowercase();
    // 取 `=` 后段（如 `crate=debug`），再取 `,` 首段。
    let seg = lower.split(',').next().unwrap_or("").trim();
    let seg = seg.rsplit('=').next().unwrap_or("").trim();
    match seg {
        "trace" => Some(log::LevelFilter::Trace),
        "debug" => Some(log::LevelFilter::Debug),
        "info" => Some(log::LevelFilter::Info),
        "warn" | "warning" => Some(log::LevelFilter::Warn),
        "error" => Some(log::LevelFilter::Error),
        "off" => Some(log::LevelFilter::Off),
        _ => None,
    }
}

pub(crate) fn resolve_level_from(
    default: log::LevelFilter,
    yezi_log: Option<&str>,
    rust_log: Option<&str>,
) -> log::LevelFilter {
    for raw in [yezi_log, rust_log].into_iter().flatten() {
        if let Some(lv) = parse_level_str(raw) {
            return lv;
        }
    }
    default
}

/// 双 cfg 分支共用：环境覆盖解析。
pub fn resolve_level(default: log::LevelFilter) -> log::LevelFilter {
    let yezi = std::env::var("YEZI_LOG").ok();
    let rust = std::env::var("RUST_LOG").ok();
    resolve_level_from(default, yezi.as_deref(), rust.as_deref())
}

/// 记录新会话启动横幅（包含版本、会话 ID、平台与运行环境摘要）。
pub fn log_startup_banner(banner: &StartupBanner<'_>) {
    let sid = new_session_id();
    let mut ev = WideEvent::new("app", format!("start v{}", env!("CARGO_PKG_VERSION")));
    ev.field("sid", sid)
        .field("os", std::env::consts::OS)
        .field("arch", std::env::consts::ARCH)
        .field("pid", std::process::id())
        .field("proxy", banner.proxy)
        .field("mirror", banner.mirror)
        .field("strict", banner.strict_errors)
        .dev("config", banner.config_source)
        .dev("db", banner.db_mode);
    ev.info();
}

/// 脱敏：遮蔽常见 token / Authorization 头 / 邮箱 / code / api_key，避免密钥落盘。
/// 无正则（no-regex），全分支字符边界安全，永不 panic。
pub fn redact(msg: &str) -> String {
    // Approval tickets are transport data, never log/display diagnostics.
    let msg = if msg.contains("install-approval:") {
        std::borrow::Cow::Owned(
            msg.split_inclusive('\n')
                .map(|line| {
                    line.split_once("install-approval:").map_or_else(
                        || line.to_owned(),
                        |(prefix, _)| {
                            format!("{prefix}{}", if line.ends_with('\n') { "\n" } else { "" })
                        },
                    )
                })
                .collect::<String>(),
        )
    } else {
        std::borrow::Cow::Borrowed(msg)
    };
    let mut out = redact_after_marker(&msg, "Bearer ");
    out = redact_after_marker(&out, "bearer ");
    out = redact_after_marker(&out, "Token ");
    out = redact_after_marker(&out, "token ");
    out = redact_kv_values(&out);
    out = redact_emails(&out);
    out
}

fn redact_after_marker(s: &str, marker: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find(marker) {
        let (head, tail) = rest.split_at(pos + marker.len());
        result.push_str(head);
        let token_end = tail
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ';' || c == ',')
            .unwrap_or(tail.len());
        if token_end > 0 {
            result.push_str("***");
            rest = &tail[token_end..];
        } else {
            rest = tail;
        }
    }
    result.push_str(rest);
    result
}

/// ASCII 大小写不敏感查找（仅 ASCII needle，字节下标恒为字符边界，无正则）。
fn find_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || from >= hb.len() {
        return None;
    }
    let first = nb[0].to_ascii_lowercase();
    let mut i = from;
    while i + nb.len() <= hb.len() {
        if hb[i].to_ascii_lowercase() == first {
            let mut ok = true;
            for k in 1..nb.len() {
                if !hb[i + k].eq_ignore_ascii_case(&nb[k]) {
                    ok = false;
                    break;
                }
            }
            if ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// 敏感键值脱敏（按键边界匹配，避免误伤路径段内子串如 `vscode`）。
fn redact_kv_values(s: &str) -> String {
    // 长键优先，避免 `code` 先吞掉 `device_code` 的尾部。
    const KEYS: [&str; 6] = [
        "device_code",
        "user_code",
        "api_key",
        "api-key",
        "apikey",
        "code",
    ];
    fn is_kv_pre(b: u8) -> bool {
        matches!(
            b,
            b'?' | b'&' | b';' | b' ' | b'\t' | b'"' | b'\'' | b'{' | b','
        )
    }
    fn is_kv_post(b: u8) -> bool {
        matches!(b, b'=' | b':' | b' ' | b'\t' | b'"' | b'\'')
    }
    let mut out = s.to_string();
    for key in KEYS {
        let mut from = 0;
        while let Some(pos) = find_ci(&out, key, from) {
            // 前边界：起始或分隔符；`vscode` 中的 `code` 前为 `s` 直接跳过。
            // `pos` 恒为 ASCII 起始字节，`pos-1` 字节索引永不 panic、不切分宽字符。
            if pos > 0 && !is_kv_pre(out.as_bytes()[pos - 1]) {
                from = pos + 1;
                continue;
            }
            // 后边界：键后紧跟 `= : 空白 引号` 才视为键值；路径 `/vscode/releases` 后为 `/` 跳过。
            let after = pos + key.len();
            if after >= out.len() || !is_kv_post(out.as_bytes()[after]) {
                from = pos + key.len();
                continue;
            }
            let mut vstart = pos + key.len();
            // 跳过分隔符：空白 / 引号 / `=` / `:`（均为 ASCII，边界安全）。
            let bytes = out.as_bytes();
            while vstart < bytes.len()
                && matches!(bytes[vstart], b' ' | b'\t' | b'"' | b'\'' | b'=' | b':')
            {
                vstart += 1;
            }
            if vstart >= out.len() {
                break;
            }
            let rest = &out[vstart..];
            let vend_rel = rest
                .find(|c: char| {
                    c.is_whitespace()
                        || c == '"'
                        || c == '\''
                        || c == ','
                        || c == ';'
                        || c == '}'
                        || c == ')'
                })
                .unwrap_or(rest.len());
            if vend_rel == 0 {
                from = vstart;
                continue;
            }
            out.replace_range(vstart..vstart + vend_rel, "***");
            from = vstart + 3;
        }
    }
    out
}

fn is_email_local(b: u8) -> bool {
    matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain(b: u8) -> bool {
    matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-')
}

/// 邮箱脱敏：`local@domain` 整体替换为 `***@***`（ASCII 扫描，宽字符原文不动）。
fn redact_emails(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut last = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let mut l = i;
            while l > 0 && is_email_local(bytes[l - 1]) {
                l -= 1;
            }
            let mut r = i + 1;
            while r < bytes.len() && is_email_domain(bytes[r]) {
                r += 1;
            }
            let domain = &s[i + 1..r];
            if l < i && r > i + 1 && domain.contains('.') && !domain.starts_with('.') {
                out.push_str(&s[last..l]);
                out.push_str("***@***");
                last = r;
                i = r;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&s[last..]);
    out
}

/// 识别允许清理和打包的日志文件（`*.log`、`*.log.bak` 与轮转切片 `*.log.<N>`）。
fn is_log_file_path(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".log") || name.ends_with(".log.bak") {
        return true;
    }
    if let Some((_, suffix)) = name.rsplit_once(".log.") {
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
    }
    false
}

/// 清理过期 / 超量日志：删除超过 `logging.keep_days` 的文件，总量超限时按 mtime 最旧先删。
pub fn prune(log_dir: &Path) {
    let (keep_days, max_total_bytes) = effective_retention();
    prune_log_dir(log_dir, keep_days, max_total_bytes);
}

/// 运行期生效的保留策略 `(keep_days, max_total_bytes)`，取自运行期配置的 `[logging]`。
fn effective_retention() -> (u64, u64) {
    let logging = &crate::config::get_project_config().logging;
    (
        logging.keep_days.max(1),
        logging.max_total_mb.max(1).saturating_mul(1024 * 1024),
    )
}

fn prune_log_dir(log_dir: &Path, keep_days: u64, max_total_bytes: u64) {
    let entries = match std::fs::read_dir(log_dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        // 只碰日志文件（含轮转切片与 .log.bak）：其他文件（含 .zip 导出包、.txt、业务 DB）一律不动。
        if !is_log_file_path(&path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        files.push((path, meta.len(), mtime));
    }

    let now = std::time::SystemTime::now();
    let keep_secs = keep_days.saturating_mul(24 * 3600);
    // 1) 按时间删除
    let mut kept: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    for (path, len, mtime) in files {
        let age_ok = now
            .duration_since(mtime)
            .map(|d| d.as_secs() <= keep_secs)
            .unwrap_or(true);
        if !age_ok {
            let _ = std::fs::remove_file(&path);
        } else {
            kept.push((path, len, mtime));
        }
    }
    // 2) 按总量删除（最旧先删）
    kept.sort_by_key(|(_, _, mtime)| *mtime);
    let mut total: u64 = kept.iter().map(|(_, len, _)| *len).sum();
    for (path, len, _) in kept {
        if total <= max_total_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// 安装 panic hook：panic 时记 error 日志（含位置信息，已脱敏）。
/// 幂等：lib::run() 首行与 main() 首行双入口重复调用只安装一次。
pub fn install_panic_hook() {
    static ONCE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic payload".to_string());
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unknown location".to_string());
            log::error!(target: "app", "panic {} at {}", redact(&payload), location);
            prev(info);
        }));
    });
}

fn write_log_bundle_zip(log_dir: &Path, out_path: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let out_file = std::fs::File::create(out_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(out_file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let entries = std::fs::read_dir(log_dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path == out_path {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() || name.ends_with(".zip") {
            continue;
        }
        // 只打包 *.log、*.log.bak 与轮转切片 *.log.<N>，避免把业务 DB / 其他杂物打进 bundle。
        if !is_log_file_path(&path) {
            continue;
        }
        let data = std::fs::read(&path).map_err(|e| e.to_string())?;
        zip.start_file(name, options).map_err(|e| e.to_string())?;
        // 导出前脱敏：文本按 lossy 解码后过 redact，禁 token / code / 邮箱原文出包。
        let clean = redact(&String::from_utf8_lossy(&data));
        zip.write_all(clean.as_bytes()).map_err(|e| e.to_string())?;
    }
    let identifier = crate::config::get_project_config()
        .app
        .effective_identifier();
    let (keep_days, max_total_bytes) = effective_retention();
    let readme = format!(
        "YeZi log bundle\nidentifier={}\nkeep_days={}\nmax_total_bytes={}\n",
        identifier, keep_days, max_total_bytes
    );
    zip.start_file("README.txt", options)
        .map_err(|e| e.to_string())?;
    zip.write_all(readme.as_bytes())
        .map_err(|e| e.to_string())?;
    zip.finish().map_err(|e| e.to_string())?;
    Ok(out_path.to_path_buf())
}

/// 将 `log_dir` 内日志脱敏打包到 `dest`（目标路径由 UI 层文件对话框提供）。
pub fn export_log_bundle_raw(log_dir: &Path, dest: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(log_dir).map_err(|e| e.to_string())?;
    write_log_bundle_zip(log_dir, dest)
}

#[cfg(test)]
#[path = "z_log_tests.rs"]
mod tests;
