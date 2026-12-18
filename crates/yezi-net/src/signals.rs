//! 运行时任务局部信号路由（限流配额 / 401 过期 / 画像更新）与共享 HTTP 客户端入口。

use crate::events::{CoreEvent, EventHub};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use tokio::sync::mpsc;
use yezi_model::models::HostQuotaEvent;

tokio::task_local! {
    static TASK_SIGNALS: RuntimeSignals;
    static REQUEST_AUTH: (u64, u64);
}

static NEXT_INSTANCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

static PROCESS_DEFAULT_SIGNALS: OnceLock<RwLock<Option<RuntimeSignals>>> = OnceLock::new();

#[derive(Default)]
struct QuotaSnapshot {
    complete: bool,
    latest: std::collections::BTreeMap<String, HostQuotaEvent>,
}

#[derive(Default)]
struct OAuthSession {
    generation: u64,
    fingerprint: Option<String>,
}

/// A request's revocation authority, bound before transport to the credential it
/// really sends and to one runtime. Neither the secret nor its digest leaves
/// the process or appears in debug output, a header, or an event.
pub struct AuthAttempt {
    stamp: Option<(RuntimeSignals, u64)>,
}

impl AuthAttempt {
    fn for_token(signals: Option<&RuntimeSignals>, token: Option<&str>) -> Self {
        let stamp = token.filter(|token| !token.is_empty()).and_then(|token| {
            let signals = signals
                .cloned()
                .or_else(|| TASK_SIGNALS.try_with(Clone::clone).ok())?;
            let fingerprint = yezi_model::sha256_digest_hex(token.as_bytes());
            let generation = {
                let session = signals.oauth_session.lock().ok()?;
                if session.fingerprint.as_ref() != Some(&fingerprint)
                    || REQUEST_AUTH
                        .try_with(|(id, gen)| {
                            *id == signals.instance_id && *gen != session.generation
                        })
                        .unwrap_or(false)
                {
                    return None;
                }
                session.generation
            };
            Some((signals, generation))
        });
        Self { stamp }
    }

    pub fn for_headers(
        signals: Option<&RuntimeSignals>,
        headers: &reqwest::header::HeaderMap,
    ) -> Self {
        let token = headers
            .get(reqwest::header::AUTHORIZATION)
            .and_then(|header| header.to_str().ok())
            .and_then(|header| header.split_once(' '))
            .filter(|(scheme, _)| {
                scheme.eq_ignore_ascii_case("bearer") || scheme.eq_ignore_ascii_case("token")
            })
            .map(|(_, token)| token);
        Self::for_token(signals, token)
    }

    /// Return the HTTP status classification even if the failed request has no
    /// authority to change the currently logged-in OAuth account.
    pub fn check_401(&self, status: u16, ctx: &str) -> bool {
        if status != 401 {
            return false;
        }
        if let Some((signals, generation)) = &self.stamp {
            if signals.is_auth_generation(*generation) {
                signals.send_auth_expired(*generation);
                log_auth_expired(ctx);
            }
        }
        true
    }
}

/// 实例级信号路由：绑定特定 `CoreRuntime` 的事件总线与后台落库/吊销通道，
/// 经 Tokio task-local 或显式注入传递，同进程内多个运行时实例（含测试）互不串扰。
#[derive(Clone)]
pub struct RuntimeSignals {
    pub(crate) clients: Arc<crate::client_registry::HttpClientRegistry>,
    events: Arc<EventHub>,
    latest_quotas: Arc<Mutex<QuotaSnapshot>>,
    quota_tx: Option<mpsc::UnboundedSender<HostQuotaEvent>>,
    auth_tx: Option<mpsc::UnboundedSender<u64>>,
    oauth_session: Arc<Mutex<OAuthSession>>,
    flights: Arc<crate::singleflight::FlightRegistry>,
    tasks: Arc<crate::lifecycle::RuntimeTasks>,
    instance_id: u64,
}

impl RuntimeSignals {
    /// 仅事件总线、无落库/吊销通道的信号路由（单测内手工构造 `AppState` 使用）。
    pub fn with_hub(events: Arc<EventHub>) -> Self {
        Self {
            events,
            clients: Default::default(),
            latest_quotas: Default::default(),
            quota_tx: None,
            auth_tx: None,
            oauth_session: Default::default(),
            flights: Default::default(),
            tasks: Default::default(),
            instance_id: NEXT_INSTANCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    pub fn with_channels(
        events: Arc<EventHub>,
        quota_tx: mpsc::UnboundedSender<HostQuotaEvent>,
        auth_tx: mpsc::UnboundedSender<u64>,
    ) -> Self {
        Self {
            events,
            clients: Default::default(),
            latest_quotas: Default::default(),
            quota_tx: Some(quota_tx),
            auth_tx: Some(auth_tx),
            oauth_session: Default::default(),
            flights: Default::default(),
            tasks: Default::default(),
            instance_id: NEXT_INSTANCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// 注册进程级兜底信号路由（仅生产运行时调用），避免未包裹 `state.scope(...)` 的路径静默丢失限流信号。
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

    /// Task-local only; never borrow a different instance’s process fallback for identity.
    pub fn scoped() -> Option<Self> {
        TASK_SIGNALS.try_with(Clone::clone).ok()
    }

    pub fn request_flights(&self) -> &crate::singleflight::FlightRegistry {
        &self.flights
    }

    /// Reuse the task group created before bootstrap has a signal channel.
    pub fn with_runtime_tasks(mut self, tasks: Arc<crate::lifecycle::RuntimeTasks>) -> Self {
        self.tasks = tasks;
        self
    }

    pub fn tasks(&self) -> &Arc<crate::lifecycle::RuntimeTasks> {
        &self.tasks
    }

    /// A cancellable worker never inherits a different runtime's signal route.
    pub fn spawn_managed(
        &self,
        handle: &tokio::runtime::Handle,
        work: impl std::future::Future<Output = ()> + Send + 'static,
    ) -> bool {
        let signals = self.clone();
        self.tasks
            .spawn_background(handle, async move { signals.scope(work).await })
            .is_some()
    }

    pub fn spawn_durable<T: Send + 'static>(
        &self,
        handle: &tokio::runtime::Handle,
        work: impl std::future::Future<Output = T> + Send + 'static,
    ) -> Option<tokio::task::JoinHandle<T>> {
        let signals = self.clone();
        self.tasks
            .spawn_durable(handle, async move { signals.scope(work).await })
    }

    pub fn instance_id(&self) -> u64 {
        self.instance_id
    }

    pub async fn scope<F: std::future::Future>(&self, fut: F) -> F::Output {
        TASK_SIGNALS.scope(self.clone(), fut).await
    }

    /// Freeze the authority of a compound request, including HTTP continuations
    /// which start only after a login has superseded the original request.
    pub async fn scope_request<F: std::future::Future>(
        &self,
        generation: u64,
        fut: F,
    ) -> F::Output {
        REQUEST_AUTH
            .scope((self.instance_id, generation), self.scope(fut))
            .await
    }

    pub fn request_generation(&self) -> u64 {
        REQUEST_AUTH
            .try_with(|(id, generation)| (*id == self.instance_id).then_some(*generation))
            .ok()
            .flatten()
            .unwrap_or_else(|| self.auth_generation())
    }

    pub fn notify_affinity_updated(&self) {
        self.events.emit(CoreEvent::AffinityUpdated);
    }

    /// Call under the Core credential-write lock for every login, revocation or
    /// logout, including a new login that presents the same token.
    pub fn replace_oauth_session(&self, oauth_token: Option<&str>) {
        let mut session = self.oauth_session.lock().unwrap_or_else(|e| e.into_inner());
        session.generation += 1;
        session.fingerprint =
            oauth_token.map(|token| yezi_model::sha256_digest_hex(token.as_bytes()));
    }

    /// Opaque credential session, distinct even if a new login has the same name or token.
    pub fn auth_generation(&self) -> u64 {
        self.oauth_session
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .generation
    }

    pub fn is_auth_generation(&self, generation: u64) -> bool {
        self.oauth_session
            .lock()
            .is_ok_and(|session| session.generation == generation)
    }

    fn send_auth_expired(&self, generation: u64) {
        if let Some(ref tx) = self.auth_tx {
            let _ = tx.send(generation);
        }
    }

    /// Explicit runtime notification, not a transport's response classifier.
    /// HTTP requests must instead retain an AuthAttempt from before sending.
    pub fn notify_auth_expired(&self) {
        if let Ok(session) = self.oauth_session.lock() {
            self.send_auth_expired(session.generation);
        }
    }

    /// Read the persisted baseline once; live observations always win, including ones
    /// received concurrently with the cold read. A failed cold read remains retryable.
    pub fn quota_snapshot(
        &self,
        cold: impl FnOnce() -> Option<Vec<HostQuotaEvent>>,
    ) -> Option<Vec<HostQuotaEvent>> {
        let lock = || self.latest_quotas.lock().unwrap_or_else(|e| e.into_inner());
        let state = lock();
        if state.complete {
            return Some(state.latest.values().cloned().collect());
        }
        drop(state);
        let baseline = cold()?;
        let mut state = lock();
        if !state.complete {
            for row in baseline {
                state
                    .latest
                    .entry(row.host.to_ascii_lowercase())
                    .or_insert(row);
            }
            state.complete = true;
        }
        Some(state.latest.values().cloned().collect())
    }

    pub fn notify_rate_limit_event(&self, ev: HostQuotaEvent) {
        let mut latest = self.latest_quotas.lock().unwrap_or_else(|e| e.into_inner());
        latest
            .latest
            .insert(ev.host.to_ascii_lowercase(), ev.clone());
        if let Some(ref tx) = self.quota_tx {
            let _ = tx.send(ev);
        }
    }
}

/// 401 统一收敛（通知 + warn 日志），返回是否命中过期。
/// 30 秒内并发请求命中 401 仅记录一条日志，避免详情并发子请求重复刷屏。
pub fn check_auth_expired_with(signals: Option<&RuntimeSignals>, status: u16, ctx: &str) -> bool {
    if status != 401 {
        return false;
    }
    if let Some(sig) = signals {
        sig.notify_auth_expired();
    } else {
        notify_auth_expired();
    }
    log_auth_expired(ctx);
    true
}

fn log_auth_expired(ctx: &str) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST_401_LOG_MS: AtomicU64 = AtomicU64::new(0);
    let now = yezi_model::now_ms();
    let prev = LAST_401_LOG_MS.load(Ordering::Relaxed);
    if now.saturating_sub(prev) >= 30_000
        && LAST_401_LOG_MS
            .compare_exchange(prev, now, Ordering::SeqCst, Ordering::Relaxed)
            .is_ok()
    {
        log::warn!(target: "oauth", "auth expired status=401 {}", ctx);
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
    crate::forge::http::api_client()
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
    let attempt = AuthAttempt::for_headers(signals, &headers);
    if let Ok(resp) = client
        .get("https://api.github.com/rate_limit")
        .headers(headers)
        .send()
        .await
    {
        let quotas = extract_rate_limit_headers(resp.headers());
        notify_rate_limit_with(signals, "github.com", resp.headers());
        attempt.check_401(resp.status().as_u16(), "op=rate-limit");
        quotas
    } else {
        None
    }
}

/// 主动探测 GitHub 配额并经当前 Tokio 任务局部 [`RuntimeSignals`] 路由（DB 落库 + 事件广播）。
pub async fn probe_and_announce_rate_limit(token: Option<&str>) -> Option<(u32, u32, Option<i64>)> {
    probe_and_announce_rate_limit_with(None, token).await
}

#[cfg(test)]
mod request_auth_tests {
    use super::*;

    #[tokio::test]
    async fn same_token_relogin_cannot_grant_an_old_continuation_revocation_authority() {
        let (quota_tx, _) = mpsc::unbounded_channel();
        let (auth_tx, mut notices) = mpsc::unbounded_channel();
        let scope = RuntimeSignals::with_channels(Arc::default(), quota_tx, auth_tx);
        scope.replace_oauth_session(Some("fixture-shared"));
        let old = scope.auth_generation();
        scope.replace_oauth_session(Some("fixture-shared"));
        let current = scope.auth_generation();
        assert_ne!(old, current);
        scope
            .scope_request(old, async {
                assert!(
                    AuthAttempt::for_token(None, Some("fixture-shared")).check_401(401, "test old")
                );
                assert!(notices.try_recv().is_err());
            })
            .await;
        scope
            .scope_request(current, async {
                assert!(AuthAttempt::for_token(None, Some("fixture-shared"))
                    .check_401(401, "test active"));
                assert_eq!(notices.try_recv().unwrap(), current);
            })
            .await;
    }
}
