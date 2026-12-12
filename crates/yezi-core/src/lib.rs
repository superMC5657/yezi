pub mod app_dirs;
pub mod config;
pub mod date_utils;
pub mod db;
pub mod deeplink;
pub mod error;
pub mod events;
pub mod forge;
pub mod github;
pub mod icons;
pub mod installer;
pub mod launchpad;
pub mod log_support;
pub mod mirror;
pub mod models;
pub mod oauth;
pub mod proxy;
pub mod recommend;
pub mod release_assets;
pub mod repositories;
pub mod runtime;
pub mod scanner;
pub mod self_update;
pub mod services;
#[cfg(test)]
pub(crate) mod test_support;
pub mod trends;
pub mod userdata;
pub mod window_size;
pub mod z_log;

pub use error::{AppError, AppErrorKind, AppResult};

use db::Database;
use events::EventHub;
use github::CatalogService;
use mirror::MirrorManager;
use runtime::RuntimeSignals;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub struct AppState {
    pub db: Arc<Mutex<Database>>,
    pub catalog: CatalogService,
    pub mirror: Mutex<MirrorManager>,
    pub github_token: Mutex<Option<String>>,
    /// 清单同步串行互斥锁：防止启动后台增量同步与设置页手动同步并发交叉写库。
    pub sync_lock: tokio::sync::Mutex<()>,
    /// 启动后台静默同步是否已完成并产生更新（前端订阅就绪后一次性消费清零，防漏接事件）。
    pub startup_catalog_synced: std::sync::atomic::AtomicBool,
    /// 在途下载任务注册表（供 `cancel_download` 协同取消并保护安装期不误取消）。
    pub downloads: crate::installer::DownloadRegistry,
    /// 按 canonical `app_id` 的安装/更新/卸载并发互斥锁。
    pub install_locks: crate::installer::InstallLockRegistry,
    /// 实例级应用数据根目录（由 `CoreRuntime::bootstrap` 解析）。
    pub data_dir: PathBuf,
    /// 实例级强类型领域事件总线。
    pub events: Arc<EventHub>,
    /// 实例级信号路由（配额落库、401 吊销与事件广播）。
    pub(crate) signals: RuntimeSignals,
}

#[cfg(test)]
impl AppState {
    pub(crate) fn test_with(db: Database, catalog: CatalogService) -> Self {
        let data_dir = std::env::temp_dir().join(format!("yezi-test-{}", std::process::id()));
        Self::test_with_dir(db, catalog, data_dir)
    }

    pub(crate) fn test_with_dir(db: Database, catalog: CatalogService, data_dir: PathBuf) -> Self {
        let events = Arc::new(EventHub::default());
        let signals = RuntimeSignals::with_hub(Arc::clone(&events));
        Self {
            db: Arc::new(Mutex::new(db)),
            catalog,
            mirror: Mutex::new(MirrorManager::new()),
            github_token: Mutex::new(None),
            sync_lock: tokio::sync::Mutex::new(()),
            startup_catalog_synced: std::sync::atomic::AtomicBool::new(false),
            downloads: crate::installer::DownloadRegistry::new(),
            install_locks: crate::installer::InstallLockRegistry::new(),
            data_dir,
            events,
            signals,
        }
    }
}

/// 集中统一秒级 Unix 时间戳，替换各模块手写 SystemTime::now() 样板。
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 集中统一毫秒级 Unix 时间戳。
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 计算数据的 SHA-256 哈希并返回小写十六进制字符串。
pub fn sha256_digest_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// 校验实际 SHA-256 哈希值与期望哈希值是否匹配（大小写不敏感且去除首尾空白）。
pub fn verify_sha256_str(actual_hex: &str, expected_hex: &str) -> bool {
    let exp = expected_hex.trim();
    let act = actual_hex.trim();
    !exp.is_empty() && !act.is_empty() && act.eq_ignore_ascii_case(exp)
}

/// 从带序戳的有界映射表中驱逐序戳最小（最早写入或最久未用）的一条记录。
pub(crate) fn evict_oldest_by_order<K, V, O>(map: &mut std::collections::HashMap<K, (V, O)>)
where
    K: Eq + std::hash::Hash + Clone,
    O: Ord + Copy,
{
    let oldest = map
        .iter()
        .min_by_key(|(_, (_, order))| *order)
        .map(|(k, _)| k.clone());
    if let Some(k) = oldest {
        map.remove(&k);
    }
}

impl AppState {
    /// 集中收敛 `state.db.lock()` 样板（含毒锁映射）。
    pub fn db(&self) -> Result<std::sync::MutexGuard<'_, Database>, String> {
        self.db.lock().map_err(|e| e.to_string())
    }

    /// 图标缓存目录（`<data_dir>/icons`）。
    pub fn icons_dir(&self) -> PathBuf {
        self.data_dir.join("icons")
    }

    /// 通用缓存目录（`<data_dir>/cache`）。
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("cache")
    }

    /// 在本实例 [`RuntimeSignals`] 任务局部作用域内执行异步逻辑，确保深层 HTTP 辅助函数把 401/配额路由到此实例。
    pub async fn scope<F: std::future::Future>(&self, fut: F) -> F::Output {
        self.signals.scope(fut).await
    }

    /// 发射亲和度画像变更事件。
    pub fn notify_affinity_updated(&self) {
        self.signals.notify_affinity_updated();
    }

    /// 触发 401 吊销 + `OAuthExpired` 通知。
    pub fn notify_auth_expired(&self) {
        self.signals.notify_auth_expired();
    }

    /// 401 统一收敛（通知 + warn 日志），返回是否命中过期。
    pub(crate) fn check_auth_expired(&self, status: u16, ctx: &str) -> bool {
        check_auth_expired_with(Some(&self.signals), status, ctx)
    }

    /// 上报响应头中的速率限制配额到本实例工作协程。
    pub fn notify_rate_limit(&self, host: &str, headers: &reqwest::header::HeaderMap) {
        notify_rate_limit_with(Some(&self.signals), host, headers);
    }

    /// 获取当前生效的 GitHub API 访问令牌（OAuth 登录令牌优先，其次主机令牌）。
    pub(crate) fn active_github_token(&self) -> Option<String> {
        // 内存命中不取库锁：调用方可能已持有 `db` 锁。
        if let Some(tok) = self
            .github_token
            .lock()
            .ok()
            .and_then(|t| t.as_deref().map(str::trim).map(str::to_string))
            .filter(|t| !t.is_empty())
        {
            return Some(tok);
        }
        let db = self.db().ok()?;
        crate::oauth::resolve_github_token(&db, &self.github_token)
    }
}

/// 401 统一收敛（通知 + warn 日志），返回是否命中过期。
/// 30 秒内并发请求命中 401 仅记录一条日志，避免详情并发子请求重复刷屏。
pub(crate) fn check_auth_expired_with(
    signals: Option<&RuntimeSignals>,
    status: u16,
    ctx: &str,
) -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST_401_LOG_MS: AtomicU64 = AtomicU64::new(0);
    if status == 401 {
        if let Some(sig) = signals {
            sig.notify_auth_expired();
        } else {
            notify_auth_expired();
        }
        let now = now_ms();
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
pub(crate) fn check_auth_expired(status: u16, ctx: &str) -> bool {
    check_auth_expired_with(None, status, ctx)
}

/// 共享 API 连接池（与 `forge::http::new_api_client` 同一池，跟随当前系统代理快照热重建）。
/// 命令层每次调用即取当前池，不持有启动期 Client。
pub fn shared_http_client() -> reqwest::Client {
    crate::forge::http::api_client(config::get_project_config().network.api_timeout_seconds)
}

/// 经当前 Tokio 任务局部 [`RuntimeSignals`] 触发 401 吊销与 `CoreEvent::OAuthExpired` 广播。
pub(crate) fn notify_auth_expired() {
    if let Some(sig) = RuntimeSignals::current() {
        sig.notify_auth_expired();
    }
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

pub(crate) fn notify_rate_limit_with(
    signals: Option<&RuntimeSignals>,
    host: &str,
    headers: &reqwest::header::HeaderMap,
) {
    if let Some((remaining, limit, reset)) = extract_rate_limit_headers(headers) {
        let ev = models::HostQuotaEvent {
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

/// 提取响应头中的限额信息并路由到当前 Tokio 任务局部 [`RuntimeSignals`]。
pub fn notify_rate_limit(host: &str, headers: &reqwest::header::HeaderMap) {
    notify_rate_limit_with(None, host, headers);
}

/// 限额低水位日志：remaining<=10% warn，用尽 error；每进程每 host 每种只记一次。
fn log_rate_limit_water_mark(host: &str, remaining: u32, limit: u32) {
    use std::collections::HashSet;
    use std::sync::Mutex;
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
pub(crate) async fn probe_and_announce_rate_limit_with(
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

/// 按当前编译配置解析平台默认应用数据目录（`preview` 通道带 `.preview` 后缀）。
pub fn resolve_default_app_data_dir() -> std::path::PathBuf {
    runtime::resolve_platform_app_data_dir(&config::get_project_config().app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_default_app_data_dir() {
        let dir = resolve_default_app_data_dir();
        let s = dir.to_string_lossy();
        assert!(
            s.ends_with("com.yezi.app.preview")
                || s.ends_with(".com.yezi.app.preview")
                || s.ends_with("com.yezi.app")
                || s.ends_with(".com.yezi.app"),
            "unexpected default data dir: {s}"
        );
    }
}
