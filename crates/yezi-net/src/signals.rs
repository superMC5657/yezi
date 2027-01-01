//! 运行时任务局部信号路由（限流配额 / 401 过期 / 画像更新）与共享 HTTP 客户端入口。

use crate::events::{CoreEvent, EventHub};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use yezi_model::models::{HostQuotaEvent, QuotaResource};

tokio::task_local! {
    static TASK_SIGNALS: RuntimeSignals;
    static REQUEST_AUTH: (u64, u64);
}

static NEXT_INSTANCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Default)]
struct QuotaSnapshot {
    complete: bool,
    latest: BTreeMap<String, HostQuotaEvent>,
    orders: BTreeMap<String, u64>,
    revision: u64,
    session_epoch: u64,
}

#[derive(Default)]
struct QuotaState {
    snapshot: Mutex<QuotaSnapshot>,
    issued: AtomicU64,
}

/// An accepted observation ordered before publication and handed to the durable worker.
#[derive(Clone)]
pub struct QuotaWrite {
    pub event: HostQuotaEvent,
    /// Only the GitHub quota slot follows this runtime's changing OAuth account.
    pub oauth_generation: Option<u64>,
}

pub fn is_github_quota_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("api.github.com")
}

fn credential(headers: &reqwest::header::HeaderMap) -> Option<&str> {
    headers
        .get(reqwest::header::AUTHORIZATION)
        .and_then(|header| header.to_str().ok())
        .and_then(|header| header.split_once(' '))
        .filter(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("bearer") || scheme.eq_ignore_ascii_case("token")
        })
        .map(|(_, token)| token)
        .filter(|token| !token.is_empty())
}

fn fingerprint(token: &str) -> String {
    yezi_model::sha256_digest_hex(token.as_bytes())
}

/// Capture provenance before sending, not while processing possibly late response headers.
pub struct QuotaAttempt {
    // Deep README/forge continuations already retain the auth attempt.
    // Keep the additional quota stamp pointer-sized across awaits.
    authority: Option<Box<QuotaAuthority>>,
}

struct QuotaAuthority {
    signals: RuntimeSignals,
    host: String,
    generation: Option<u64>,
    network_epoch: u64,
}

impl QuotaAttempt {
    pub fn for_headers(
        signals: Option<&RuntimeSignals>,
        host: &str,
        headers: &reqwest::header::HeaderMap,
    ) -> Self {
        let host = host.trim().to_ascii_lowercase();
        let authority = signals
            .cloned()
            .or_else(RuntimeSignals::current)
            .and_then(|signals| {
                let mut generation = None;
                if is_github_quota_host(&host) {
                    let request = signals.request_generation();
                    let session = signals.oauth_session.lock().ok()?;
                    let sent = credential(headers).map(fingerprint);
                    if request != session.generation || sent != session.quota_fingerprint {
                        return None;
                    }
                    generation = Some(request);
                }
                Some(Box::new(QuotaAuthority {
                    network_epoch: signals.android_route().0,
                    signals,
                    host,
                    generation,
                }))
            });
        Self { authority }
    }

    /// A retry may switch transports, but must keep the original credential authority.
    pub(crate) fn bind_android_route(&mut self, epoch: u64) {
        if let Some(authority) = &mut self.authority {
            authority.network_epoch = epoch;
        }
    }

    /// Reserve an order for an actual transport attempt, including retries.
    pub fn order(&self) -> u64 {
        self.authority
            .as_ref()
            .map_or(0, |authority| authority.signals.next_quota_order())
    }

    pub fn observe(&self, order: u64, status: u16, headers: &reqwest::header::HeaderMap) {
        self.observe_resource(order, status, headers, QuotaResource::Core);
    }

    pub fn observe_graphql(&self, order: u64, status: u16, headers: &reqwest::header::HeaderMap) {
        self.observe_resource(order, status, headers, QuotaResource::Graphql);
    }

    fn observe_resource(
        &self,
        order: u64,
        status: u16,
        headers: &reqwest::header::HeaderMap,
        default: QuotaResource,
    ) {
        if status == 401 {
            return;
        }
        let Some(authority) = self.authority.as_deref() else {
            return;
        };
        let QuotaAuthority {
            signals,
            host,
            generation,
            network_epoch,
        } = authority;
        let Some((remaining, limit, reset)) = extract_rate_limit_headers(headers) else {
            return;
        };
        let Some(resource) = quota_resource(host, headers, default) else {
            return;
        };
        signals.accept_quota(
            quota_payload(host, resource, remaining, limit, reset),
            *generation,
            *network_epoch,
            order,
        );
    }
}

#[derive(Default)]
struct OAuthSession {
    generation: u64,
    revoking: bool,
    fingerprint: Option<String>,
    quota_fingerprint: Option<String>,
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
                signals.net.warn_auth_expired(ctx);
            }
        }
        true
    }
}

/// 实例级信号路由：绑定特定 `CoreRuntime` 的事件总线与后台落库/吊销通道，
/// 经 Tokio task-local 或显式注入传递，同进程内多个运行时实例（含测试）互不串扰。
#[derive(Clone)]
pub struct RuntimeSignals {
    pub(crate) net: Arc<crate::context::NetContext>,
    events: Arc<EventHub>,
    latest_quotas: Arc<QuotaState>,
    quota_tx: Option<mpsc::UnboundedSender<QuotaWrite>>,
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
            net: Default::default(),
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
        quota_tx: mpsc::UnboundedSender<QuotaWrite>,
        auth_tx: mpsc::UnboundedSender<u64>,
    ) -> Self {
        Self::with_channels_in(events, quota_tx, auth_tx, Arc::default())
    }

    pub fn with_channels_in(
        events: Arc<EventHub>,
        quota_tx: mpsc::UnboundedSender<QuotaWrite>,
        auth_tx: mpsc::UnboundedSender<u64>,
        net: Arc<crate::context::NetContext>,
    ) -> Self {
        let mut instance = Self::with_hub(events);
        instance.net = net;
        instance.quota_tx = Some(quota_tx);
        instance.auth_tx = Some(auth_tx);
        instance
    }

    pub fn net(&self) -> &crate::context::NetContext {
        &self.net
    }

    pub fn android_route(&self) -> (u64, crate::proxy::AndroidProxyStatus) {
        self.net.proxy.android_route()
    }

    /// Android network handles cannot prove that a persisted quota belongs
    /// to this route, even while registration is pending or unavailable.
    fn durable_quotas(network_epoch: u64) -> bool {
        !cfg!(target_os = "android") && network_epoch == 0
    }

    /// The first native observation also retires pre-registration requests.
    pub fn update_android_network(&self, facts: crate::proxy::AndroidNetwork) -> bool {
        let mut latest = self
            .latest_quotas
            .snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !self.net.proxy.push_android(facts) {
            return false;
        }
        latest.latest.clear();
        latest.orders.clear();
        latest.complete = true;
        latest.revision += 1;
        true
    }

    pub fn current() -> Option<Self> {
        Self::scoped()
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

    pub fn notify_catalog_synced(&self) {
        self.events.emit(CoreEvent::CatalogSynced);
    }

    pub fn notify_affinity_updated(&self) {
        self.events.emit(CoreEvent::AffinityUpdated);
    }

    /// Call under the Core credential-write lock for every login, revocation or
    /// logout, including a new login that presents the same token.
    pub fn replace_oauth_session(&self, oauth_token: Option<&str>) {
        self.replace_oauth_session_with_fallback(oauth_token, None);
    }

    /// PAT fallback can observe quotas but never acquires authority to revoke OAuth.
    pub fn replace_oauth_session_with_fallback(
        &self,
        oauth_token: Option<&str>,
        fallback: Option<&str>,
    ) {
        let mut session = self.oauth_session.lock().unwrap_or_else(|e| e.into_inner());
        let announce = session.generation != 0;
        session.generation += 1;
        session.revoking = false;
        session.fingerprint = oauth_token.map(fingerprint);
        session.quota_fingerprint = oauth_token.or(fallback).map(fingerprint);
        let mut quotas = self
            .latest_quotas
            .snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        quotas.session_epoch = session.generation;
        if announce {
            for resource in [
                QuotaResource::Core,
                QuotaResource::Search,
                QuotaResource::Graphql,
            ] {
                for host in ["api.github.com", "github.com"] {
                    let key = resource.key(host);
                    quotas.orders.remove(&key);
                    if quotas.latest.remove(&key).is_none() && resource != QuotaResource::Core {
                        continue;
                    }
                    quotas.revision += 1;
                    self.events.emit(CoreEvent::QuotaUpdated(HostQuotaEvent {
                        host: host.into(),
                        resource,
                        rate_limit_remaining: None,
                        rate_limit_limit: None,
                        rate_limit_reset: None,
                        revision: quotas.revision,
                    }));
                }
            }
        }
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

    /// Sensitive deliveries must stop as soon as a valid 401 is queued, including
    /// the interval before the credential writer can acquire the database lock.
    pub fn active_auth_generation(&self, token: Option<&str>) -> Option<u64> {
        let session = self.oauth_session.lock().ok()?;
        (!session.revoking && token.map(fingerprint) == session.fingerprint)
            .then_some(session.generation)
    }

    fn send_auth_expired(&self, generation: u64) {
        if let Some(ref tx) = self.auth_tx {
            let mut session = self.oauth_session.lock().unwrap_or_else(|e| e.into_inner());
            if session.generation == generation {
                session.revoking = true;
                let _ = tx.send(generation);
            }
        }
    }

    /// Explicit runtime notification, not a transport's response classifier.
    /// HTTP requests must instead retain an AuthAttempt from before sending.
    pub fn notify_auth_expired(&self) {
        self.send_auth_expired(self.auth_generation());
    }

    /// Read a persisted baseline once. A missing read never claims a full snapshot.
    pub fn quota_snapshot(
        &self,
        cold: impl FnOnce() -> Option<Vec<HostQuotaEvent>>,
    ) -> Option<Vec<HostQuotaEvent>> {
        self.quota_snapshot_marked(cold).map(|(rows, _)| rows)
    }

    pub fn quota_snapshot_marked(
        &self,
        cold: impl FnOnce() -> Option<Vec<HostQuotaEvent>>,
    ) -> Option<(Vec<HostQuotaEvent>, u64)> {
        let lock = || {
            self.latest_quotas
                .snapshot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        };
        let state = lock();
        if state.complete || !Self::durable_quotas(self.android_route().0) {
            return Some((state.latest.values().cloned().collect(), state.revision));
        }
        let epoch = state.session_epoch;
        drop(state);
        let baseline = cold()?;
        let mut state = lock();
        if !state.complete && state.session_epoch != epoch {
            return None;
        }
        if !state.complete {
            for row in baseline {
                state
                    .latest
                    .entry(row.resource.key(&row.host))
                    .or_insert(row);
            }
            state.complete = true;
        }
        Some((state.latest.values().cloned().collect(), state.revision))
    }

    fn next_quota_order(&self) -> u64 {
        self.latest_quotas.issued.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Trusted, synchronous runtime injection. HTTP transports must use QuotaAttempt.
    pub fn notify_rate_limit_event(&self, ev: HostQuotaEvent) {
        let generation = is_github_quota_host(ev.host.trim()).then(|| self.request_generation());
        self.accept_quota(
            ev,
            generation,
            self.android_route().0,
            self.next_quota_order(),
        );
    }

    fn accept_quota(
        &self,
        mut ev: HostQuotaEvent,
        generation: Option<u64>,
        network_epoch: u64,
        order: u64,
    ) -> bool {
        ev.host = ev.host.trim().to_ascii_lowercase();
        if ev.host.is_empty() {
            return false;
        }
        let session = self.oauth_session.lock().unwrap_or_else(|e| e.into_inner());
        if generation.is_some_and(|g| g != session.generation) {
            return false;
        }
        let mut latest = self
            .latest_quotas
            .snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if network_epoch != self.android_route().0 {
            return false;
        }
        let key = ev.resource.key(&ev.host);
        if latest.orders.get(&key).is_some_and(|old| order <= *old)
            || latest.latest.get(&key).is_some_and(|old| {
                old.rate_limit_reset
                    .zip(ev.rate_limit_reset)
                    .is_some_and(|(old, new)| new < old)
            })
        {
            return false;
        }
        ev.revision = latest.revision + 1;
        if let Some(tx) = self
            .quota_tx
            .as_ref()
            .filter(|_| ev.resource == QuotaResource::Core && Self::durable_quotas(network_epoch))
        {
            if tx
                .send(QuotaWrite {
                    event: ev.clone(),
                    oauth_generation: generation,
                })
                .is_err()
            {
                return false;
            }
        }
        latest.revision = ev.revision;
        latest.orders.insert(key.clone(), order);
        latest.latest.insert(key.clone(), ev.clone());
        let warning = ev
            .rate_limit_remaining
            .zip(ev.rate_limit_limit)
            .map(|(r, l)| (r, l, ev.rate_limit_reset));
        self.events.emit(CoreEvent::QuotaUpdated(ev));
        drop(latest);
        drop(session);
        if let Some((remaining, limit, reset)) = warning {
            self.net
                .observe_quota_warning(&key, remaining, limit, reset);
        }
        true
    }
}

/// 401 统一收敛（通知 + warn 日志），返回是否命中过期。
/// 30 秒内并发请求命中 401 仅记录一条日志，避免详情并发子请求重复刷屏。
pub fn check_auth_expired_with(signals: Option<&RuntimeSignals>, status: u16, ctx: &str) -> bool {
    if status != 401 {
        return false;
    }
    if let Some(sig) = signals.cloned().or_else(RuntimeSignals::scoped) {
        sig.notify_auth_expired();
        sig.net.warn_auth_expired(ctx);
    }
    true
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

// 不把未知的 GitHub 资源计入 REST 主配额。GraphQL 由请求端点确定，即使响应缺少资源头。
fn quota_resource(
    host: &str,
    headers: &reqwest::header::HeaderMap,
    default: QuotaResource,
) -> Option<QuotaResource> {
    if !is_github_quota_host(host) || default == QuotaResource::Graphql {
        return Some(default);
    }
    let Some(raw) = headers.get("x-ratelimit-resource") else {
        return Some(default);
    };
    match raw.to_str().ok()?.trim() {
        "core" => Some(QuotaResource::Core),
        "search" => Some(QuotaResource::Search),
        "graphql" => Some(QuotaResource::Graphql),
        _ => None,
    }
}

fn quota_payload(
    host: &str,
    resource: QuotaResource,
    remaining: u32,
    limit: u32,
    reset: Option<i64>,
) -> HostQuotaEvent {
    HostQuotaEvent {
        host: host.to_ascii_lowercase(),
        resource,
        rate_limit_remaining: Some(remaining),
        rate_limit_limit: Some(limit),
        rate_limit_reset: reset,
        revision: 0,
    }
}

pub fn notify_rate_limit_with(
    signals: Option<&RuntimeSignals>,
    host: &str,
    headers: &reqwest::header::HeaderMap,
) {
    if let Some((remaining, limit, reset)) = extract_rate_limit_headers(headers) {
        let Some(resource) = quota_resource(host, headers, QuotaResource::Core) else {
            return;
        };
        let ev = quota_payload(host, resource, remaining, limit, reset);
        if let Some(sig) = signals.cloned().or_else(RuntimeSignals::scoped) {
            sig.notify_rate_limit_event(ev);
        } else {
            crate::context::NetContext::current().observe_quota_warning(
                &resource.key(host),
                remaining,
                limit,
                reset,
            );
        }
    }
}

pub fn notify_rate_limit(host: &str, headers: &reqwest::header::HeaderMap) {
    notify_rate_limit_with(None, host, headers);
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
    let client = match signals {
        Some(signals) => crate::client_registry::configured_for(
            signals.net(),
            crate::client_registry::PoolKind::Api,
            &[],
        )
        .ok()?,
        None => shared_http_client(),
    };
    let headers = probe_headers(token);
    let attempt = AuthAttempt::for_headers(signals, &headers);
    let quota = QuotaAttempt::for_headers(signals, "github.com", &headers);
    let order = quota.order();
    if let Ok(resp) = client
        .get("https://api.github.com/rate_limit")
        .headers(headers)
        .send()
        .await
    {
        let quotas = extract_rate_limit_headers(resp.headers());
        quota.observe(order, resp.status().as_u16(), resp.headers());
        attempt.check_401(resp.status().as_u16(), "op=rate-limit");
        quotas
    } else {
        None
    }
}

#[cfg(test)]
mod request_auth_tests {
    use super::*;

    #[test]
    fn github_quota_resources_order_independently_and_expire_together() {
        let (tx, mut writes) = mpsc::unbounded_channel();
        let (auth, _) = mpsc::unbounded_channel();
        let hub = Arc::new(EventHub::default());
        let mut events = hub.subscribe();
        let signals = RuntimeSignals::with_channels(hub, tx, auth);
        signals.replace_oauth_session(Some("fixture"));
        let mut sent = reqwest::header::HeaderMap::new();
        sent.insert("authorization", "Bearer fixture".parse().unwrap());
        let attempt = QuotaAttempt::for_headers(Some(&signals), "github.com", &sent);
        let reply = |kind: &str, remaining: &str, reset: &str| {
            let mut h = reqwest::header::HeaderMap::new();
            h.insert("x-ratelimit-resource", kind.parse().unwrap());
            h.insert("x-ratelimit-remaining", remaining.parse().unwrap());
            h.insert("x-ratelimit-limit", "100".parse().unwrap());
            h.insert("x-ratelimit-reset", reset.parse().unwrap());
            h
        };
        let earlier = attempt.order();
        let later = attempt.order();
        attempt.observe(attempt.order(), 200, &reply("core", "90", "4000"));
        attempt.observe(later, 403, &reply("search", "0", "100"));
        attempt.observe(earlier, 200, &reply("search", "9", "100"));
        attempt.observe(attempt.order(), 200, &reply("graphql", "75", "3000"));
        attempt.observe(attempt.order(), 200, &reply("other", "1", "9000"));
        let rows = signals.quota_snapshot(|| Some(vec![])).unwrap();
        assert_eq!(rows.len(), 3);
        for (resource, remaining, reset) in [
            (QuotaResource::Core, 90, 4000),
            (QuotaResource::Graphql, 75, 3000),
            (QuotaResource::Search, 0, 100),
        ] {
            let row = rows.iter().find(|q| q.resource == resource).unwrap();
            assert_eq!(
                (row.rate_limit_remaining, row.rate_limit_reset),
                (Some(remaining), Some(reset))
            );
        }
        assert_eq!(
            writes.try_recv().unwrap().event.resource,
            QuotaResource::Core
        );
        assert!(writes.try_recv().is_err());
        signals.replace_oauth_session(Some("fixture"));
        attempt.observe(attempt.order(), 200, &reply("graphql", "50", "4000"));
        assert!(signals.quota_snapshot(|| None).unwrap().is_empty());
        let mut cleared = Vec::new();
        while let Ok(CoreEvent::QuotaUpdated(q)) = events.try_recv() {
            if q.rate_limit_remaining.is_none() && q.host == "github.com" {
                cleared.push(q.resource);
            }
        }
        assert_eq!(
            cleared,
            [
                QuotaResource::Core,
                QuotaResource::Search,
                QuotaResource::Graphql
            ]
        );
    }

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
