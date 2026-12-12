//! 运行时路径解析、任务局部信号路由（限流配额 / 401 过期）与共享 HTTP 客户端入口。

use crate::config::AppConfig;
use crate::events::{CoreEvent, EventHub};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use tokio::sync::mpsc;
use yezi_model::models::HostQuotaEvent;

tokio::task_local! {
    static TASK_SIGNALS: RuntimeSignals;
}

static PROCESS_DEFAULT_SIGNALS: OnceLock<RwLock<Option<RuntimeSignals>>> = OnceLock::new();

/// 运行时解析出的关键目录路径集合。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimePaths {
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub cache_dir: PathBuf,
}

/// 实例级信号路由：绑定特定 `CoreRuntime` 的事件总线与后台落库/吊销通道，
/// 经 Tokio task-local 或显式注入传递，同进程内多个运行时实例（含测试）互不串扰。
#[derive(Clone)]
pub struct RuntimeSignals {
    events: Arc<EventHub>,
    quota_tx: Option<mpsc::UnboundedSender<HostQuotaEvent>>,
    auth_tx: Option<mpsc::UnboundedSender<()>>,
}

impl RuntimeSignals {
    /// 仅事件总线、无落库/吊销通道的信号路由（单测内手工构造 `AppState` 使用）。
    pub fn with_hub(events: Arc<EventHub>) -> Self {
        Self {
            events,
            quota_tx: None,
            auth_tx: None,
        }
    }

    pub fn with_channels(
        events: Arc<EventHub>,
        quota_tx: mpsc::UnboundedSender<HostQuotaEvent>,
        auth_tx: mpsc::UnboundedSender<()>,
    ) -> Self {
        Self {
            events,
            quota_tx: Some(quota_tx),
            auth_tx: Some(auth_tx),
        }
    }

    /// 注册进程级兜底信号路由（仅生产运行时调用），避免未包裹 `state.scope(...)` 的路径静默丢失 401/限流信号。
    /// 任务局部作用域始终优先，因此同进程多实例测试互不串扰。
    pub fn install_process_default(&self) {
        let cell = PROCESS_DEFAULT_SIGNALS.get_or_init(|| RwLock::new(None));
        if let Ok(mut guard) = cell.write() {
            *guard = Some(self.clone());
        }
    }

    pub fn current() -> Option<Self> {
        TASK_SIGNALS.try_with(Clone::clone).ok().or_else(|| {
            PROCESS_DEFAULT_SIGNALS
                .get()
                .and_then(|cell| cell.read().ok())
                .and_then(|guard| guard.clone())
        })
    }

    pub async fn scope<F: std::future::Future>(&self, fut: F) -> F::Output {
        TASK_SIGNALS.scope(self.clone(), fut).await
    }

    pub fn notify_affinity_updated(&self) {
        self.events.emit(CoreEvent::AffinityUpdated);
    }

    pub fn notify_auth_expired(&self) {
        if let Some(ref tx) = self.auth_tx {
            let _ = tx.send(());
        }
    }

    pub fn notify_rate_limit_event(&self, ev: HostQuotaEvent) {
        if let Some(ref tx) = self.quota_tx {
            let _ = tx.send(ev);
        }
    }
}

pub fn resolve_platform_app_data_dir_for_os(
    os: &str,
    identifier: &str,
    app_data: Option<&str>,
    xdg_config_home: Option<&str>,
    home: Option<&str>,
    user_profile: Option<&str>,
) -> PathBuf {
    crate::app_dirs::resolve_platform_config_dir_for_os(
        os,
        identifier,
        crate::app_dirs::PlatformEnv {
            app_data: app_data.map(std::ffi::OsStr::new),
            xdg_config_home: xdg_config_home.map(std::ffi::OsStr::new),
            home: home.map(std::ffi::OsStr::new),
            user_profile: user_profile.map(std::ffi::OsStr::new),
            local_app_data: None,
            xdg_data_home: None,
        },
    )
}

pub fn resolve_platform_app_data_dir(app: &AppConfig) -> PathBuf {
    let env = crate::app_dirs::OwnedPlatformEnv::from_process();
    crate::app_dirs::resolve_platform_config_dir_for_os(
        std::env::consts::OS,
        &app.effective_identifier(),
        env.as_ref(),
    )
}

/// 按当前编译配置解析平台默认应用数据目录（`preview` 通道带 `.preview` 后缀）。
pub fn resolve_default_app_data_dir() -> PathBuf {
    resolve_platform_app_data_dir(&crate::config::get_project_config().app)
}

/// 401 统一收敛（通知 + warn 日志），返回是否命中过期。
/// 30 秒内并发请求命中 401 仅记录一条日志，避免详情并发子请求重复刷屏。
pub fn check_auth_expired_with(signals: Option<&RuntimeSignals>, status: u16, ctx: &str) -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST_401_LOG_MS: AtomicU64 = AtomicU64::new(0);
    if status == 401 {
        if let Some(sig) = signals {
            sig.notify_auth_expired();
        } else {
            notify_auth_expired();
        }
        let now = yezi_model::now_ms();
        let prev = LAST_401_LOG_MS.load(Ordering::Relaxed);
        if now.saturating_sub(prev) >= 30_000
            && LAST_401_LOG_MS
                .compare_exchange(prev, now, Ordering::SeqCst, Ordering::Relaxed)
                .is_ok()
        {
            log::warn!(target: "oauth", "auth expired status=401 {}", ctx);
        }
        true
    } else {
        false
    }
}

/// 401 统一收敛（经当前 Tokio 任务局部 [`RuntimeSignals`] 路由），返回是否命中过期。
pub fn check_auth_expired(status: u16, ctx: &str) -> bool {
    check_auth_expired_with(None, status, ctx)
}

/// 经当前 Tokio 任务局部 [`RuntimeSignals`] 触发 401 吊销与 `CoreEvent::OAuthExpired` 广播。
pub fn notify_auth_expired() {
    if let Some(sig) = RuntimeSignals::current() {
        sig.notify_auth_expired();
    }
}

/// 共享 API 连接池（与 `forge::http::new_api_client` 同一池，跟随当前系统代理快照热重建）。
/// 命令层每次调用即取当前池，不持有启动期 Client。
pub fn shared_http_client() -> reqwest::Client {
    crate::forge::http::api_client(
        crate::config::get_project_config()
            .network
            .api_timeout_seconds,
    )
}

pub fn extract_rate_limit_headers(
    headers: &reqwest::header::HeaderMap,
) -> Option<(u32, u32, Option<i64>)> {
    let remaining = headers
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u32>().ok())?;
    let limit = headers
        .get("x-ratelimit-limit")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u32>().ok())?;
    let reset = headers
        .get("x-ratelimit-reset")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok());
    Some((remaining, limit, reset))
}

pub fn notify_rate_limit_with(
    signals: Option<&RuntimeSignals>,
    host: &str,
    headers: &reqwest::header::HeaderMap,
) {
    if let Some((remaining, limit, reset)) = extract_rate_limit_headers(headers) {
        let ev = HostQuotaEvent {
            host: host.to_lowercase(),
            rate_limit_remaining: Some(remaining),
            rate_limit_limit: Some(limit),
            rate_limit_reset: reset,
        };
        if let Some(sig) = signals {
            sig.notify_rate_limit_event(ev);
        } else if let Some(sig) = RuntimeSignals::current() {
            sig.notify_rate_limit_event(ev);
        }
        log_rate_limit_water_mark(host, remaining, limit);
    }
}

pub fn notify_rate_limit(host: &str, headers: &reqwest::header::HeaderMap) {
    notify_rate_limit_with(None, host, headers);
}

fn log_rate_limit_water_mark(host: &str, remaining: u32, limit: u32) {
    static WARNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    if limit == 0 {
        return;
    }
    let kind: Option<&str> = if remaining == 0 {
        Some("exhausted")
    } else if remaining.saturating_mul(10) <= limit {
        Some("low")
    } else {
        None
    };
    let Some(kind) = kind else { return };
    let key = format!("{}:{}", host.to_lowercase(), kind);
    let first = WARNED
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .map(|mut g| g.insert(key))
        .unwrap_or(false);
    if !first {
        return;
    }
    if kind == "exhausted" {
        log::error!(
            target: "network",
            "rate limit exhausted host={} remaining=0 limit={}",
            host.to_lowercase(),
            limit
        );
    } else {
        log::warn!(
            target: "network",
            "rate limit low host={} remaining={}/{}",
            host.to_lowercase(),
            remaining,
            limit
        );
    }
}

/// 探针请求头收敛（委托 `forge::http` SSOT，与 `oauth::star::auth_headers` 同值）。
fn probe_headers(token: Option<&str>) -> reqwest::header::HeaderMap {
    crate::forge::http::api_headers(
        crate::forge::http::GITHUB_ACCEPT_VALUE,
        token,
        crate::forge::http::AuthScheme::Bearer,
    )
}

/// 主动探测 GitHub 配额并经指定 [`RuntimeSignals`] 路由（DB 落库 + 事件广播）。
pub async fn probe_and_announce_rate_limit_with(
    signals: Option<&RuntimeSignals>,
    token: Option<&str>,
) -> Option<(u32, u32, Option<i64>)> {
    let client = shared_http_client();
    let headers = probe_headers(token);
    if let Ok(resp) = client
        .get("https://api.github.com/rate_limit")
        .headers(headers)
        .send()
        .await
    {
        let quotas = extract_rate_limit_headers(resp.headers());
        notify_rate_limit_with(signals, "github.com", resp.headers());
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            if let Some(sig) = signals {
                sig.notify_auth_expired();
            } else {
                notify_auth_expired();
            }
        }
        quotas
    } else {
        None
    }
}

/// 主动探测 GitHub 配额并经当前 Tokio 任务局部 [`RuntimeSignals`] 路由（DB 落库 + 事件广播）。
pub async fn probe_and_announce_rate_limit(token: Option<&str>) -> Option<(u32, u32, Option<i64>)> {
    probe_and_announce_rate_limit_with(None, token).await
}
