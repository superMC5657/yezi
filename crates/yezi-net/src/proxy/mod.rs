//! 出站系统代理管理：运行期动态快照、per-client `no_proxy` 豁免与按签名重建连接池。

mod android;
pub use android::{AndroidNetwork, AndroidProxy, AndroidProxyStatus};
#[cfg(target_os = "linux")]
pub mod linux;
pub mod macos;
pub mod windows;

use reqwest::{ClientBuilder, NoProxy, Proxy};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 镜像默认 host 基线常量（直连豁免，见 `mirror::DEFAULT_GH_PROXY`）。
pub const GH_PROXY_HOST: &str = "gh-proxy.com";
/// 趋势 doforce host 基线常量：直连优先、失败经系统代理回退（见 `trends::http::fetch_trends_text`）。
pub const TREND_HOST: &str = "trend.doforce.dpdns.org";
/// 系统代理快照采样冷却：冷却内高频请求直接命中内存快照，零注册表/子进程开销。
pub const PROXY_CACHE_TTL_MS: u64 = 5_000;

/// 自更新与公共清单使用的固定镜像，不是用户选择的安装包镜像。
pub fn default_mirror_host() -> String {
    GH_PROXY_HOST.to_string()
}

/// 运行期生效的趋势聚合源 host（派生自 `trends.doforce_url`，默认在 `[compile_locks]` 锁定，回退 `TREND_HOST`）。
pub fn trend_host() -> String {
    let url = &crate::config::get_project_config().trends.doforce_url;
    host_of_url(url).unwrap_or_else(|| TREND_HOST.to_string())
}

/// 系统代理快照的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProxySource {
    /// 启动期外部终端 env。
    Env,
    /// Windows 注册表 Internet Settings。
    Windows,
    /// Linux GNOME `gsettings`。
    Gnome,
    /// macOS `scutil --proxy`。
    MacOs,
    /// Native default-network changes retire sockets even if the proxy is unchanged.
    Android(u64),
    /// 无代理（直连）。
    #[default]
    None,
}

impl ProxySource {
    /// 日志 / 摘要用短名。
    pub fn as_str(self) -> &'static str {
        match self {
            ProxySource::Env => "env",
            ProxySource::Windows => "win",
            ProxySource::Gnome => "gnome",
            ProxySource::MacOs => "macos",
            ProxySource::Android(_) => "android",
            ProxySource::None => "none",
        }
    }
}

impl std::fmt::Display for ProxySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProxySnapshot {
    pub http: Option<String>,
    pub https: Option<String>,
    pub all: Option<String>,
    /// 来源侧绕过列表（env `NO_PROXY` / Windows `ProxyOverride` / GNOME `ignore-hosts` /
    /// macOS `ExceptionsList`），已归一为 `reqwest::NoProxy` 可解析形态。
    pub no_proxy_entries: Vec<String>,
    pub source: ProxySource,
}

impl ProxySnapshot {
    /// 直连快照（无任何代理）。
    pub fn direct() -> Self {
        Self::default()
    }

    /// http scheme 实际生效的代理（`http` 缺省回退 `all`）。
    pub fn http_effective(&self) -> Option<&str> {
        self.http.as_deref().or(self.all.as_deref())
    }

    /// https scheme 实际生效的代理（`https` 缺省回退 `all`）。
    pub fn https_effective(&self) -> Option<&str> {
        self.https.as_deref().or(self.all.as_deref())
    }

    pub fn has_proxy(&self) -> bool {
        self.http_effective().is_some() || self.https_effective().is_some()
    }

    /// 脱敏摘要（启动横幅与变更日志用）：`win(127.0.0.1)` / `none`，只含 host。
    pub fn summary(&self) -> String {
        if !self.has_proxy() {
            return "none".to_string();
        }
        let host = self
            .https_effective()
            .or(self.http_effective())
            .and_then(host_of_url)
            .unwrap_or_else(|| "unknown".to_string());
        format!("{}({})", self.source, host)
    }

    /// 确定性签名：http/https/all 生效值 + 合并后 `no_proxy`。相同签名即可复用同一连接池。
    pub fn signature(&self, extra_hosts: &[String]) -> String {
        let mut key = format!(
            "http={}|https={}|all={}|np={}",
            self.http.as_deref().unwrap_or(""),
            self.https.as_deref().unwrap_or(""),
            self.all.as_deref().unwrap_or(""),
            merged_no_proxy_for(self, extra_hosts)
        );
        if let ProxySource::Android(epoch) = self.source {
            key.push_str(&format!("|network={epoch}"));
        }
        key
    }
}

/// 默认 `no_proxy` 豁免条目（本地回环与当前默认加速镜像 host）。
pub fn default_no_proxy_entries() -> Vec<String> {
    vec![
        "localhost".to_string(),
        "127.0.0.1".to_string(),
        "::1".to_string(),
        default_mirror_host(),
    ]
}

/// 归一化单个代理地址，要求带有效 scheme 或 `host:port`（拒绝裸词返回 `None`）。
pub fn normalize_single_proxy_addr(raw: &str) -> Option<String> {
    let addr = raw.trim();
    if addr.is_empty() {
        return None;
    }
    let lower = addr.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("socks5://")
        || lower.starts_with("socks5h://")
        || lower.starts_with("socks4://")
        || lower.starts_with("socks4a://")
    {
        Some(addr.to_string())
    } else if addr.contains(':') {
        Some(format!("http://{}", addr))
    } else {
        None
    }
}

/// 绕过列表条目归一（Windows `ProxyOverride` / macOS `ExceptionsList` 共用）：
/// `*.corp.local` → `.corp.local`；其余含 `*` 的通配（如 `192.168.*`）`NoProxy` 无法解析，跳过；
/// 单独的 `*` 保留（`NoProxy` 语义为全部直连）。
pub(crate) fn normalize_bypass_entry(raw: &str) -> Option<String> {
    let t = raw.trim().trim_matches('"').trim();
    if t.is_empty() {
        return None;
    }
    if t == "*" {
        return Some("*".to_string());
    }
    let t = t.strip_prefix('*').unwrap_or(t);
    if t.contains('*') || t.is_empty() || t == "." {
        return None;
    }
    Some(t.to_string())
}

/// 取 URL 的 host（小写），失败返回 `None`（不回显完整 URL/query）。
pub fn host_of_url(url: &str) -> Option<String> {
    let h = crate::log_support::host_of(url);
    if h.is_empty() || h == "unknown" {
        None
    } else {
        Some(h)
    }
}

/// host→`extra_hosts` 收敛 helper（单一来源）：URL host 转 per-client `no_proxy` extra。
/// 空/`unknown`/解析失败返回空 `Vec`（调用方不追加豁免），无全局副作用。
pub fn proxy_hosts_for(url: &str) -> Vec<String> {
    match host_of_url(url) {
        Some(h) => vec![h],
        None => Vec::new(),
    }
}

fn split_no_proxy_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn env_non_empty(keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        std::env::var(k)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

/// 从进程 env 读取代理（纯读取，不写回）。无任何代理 URL 时 `source = "none"`，
/// 但仍保留 `NO_PROXY` 条目供合并。
fn read_env_proxy() -> ProxySnapshot {
    let http = env_non_empty(&["HTTP_PROXY", "http_proxy"]);
    let https = env_non_empty(&["HTTPS_PROXY", "https_proxy"]);
    let all = env_non_empty(&["ALL_PROXY", "all_proxy"]);
    let mut no_proxy_entries = Vec::new();
    for raw in [
        std::env::var("NO_PROXY").unwrap_or_default(),
        std::env::var("no_proxy").unwrap_or_default(),
    ] {
        no_proxy_entries.extend(split_no_proxy_list(&raw));
    }
    let has_url = http.is_some() || https.is_some() || all.is_some();
    ProxySnapshot {
        http,
        https,
        all,
        no_proxy_entries,
        source: if has_url {
            ProxySource::Env
        } else {
            ProxySource::None
        },
    }
}

static INITIAL_ENV_PROXY: OnceLock<ProxySnapshot> = OnceLock::new();

/// 启动期外部 env 代理（终端显式 export 的 `HTTP(S)_PROXY` / `ALL_PROXY` / `NO_PROXY`）。
/// 首次调用时读取并冻结；进程 env 此后不再参与求值，也从不被本模块写入。
fn initial_env_proxy() -> &'static ProxySnapshot {
    INITIAL_ENV_PROXY.get_or_init(read_env_proxy)
}

/// OS 实时系统代理读取（不含 env）。
fn probe_os_proxy() -> ProxySnapshot {
    #[cfg(target_os = "windows")]
    {
        windows::read_windows_proxy()
    }
    #[cfg(target_os = "linux")]
    {
        linux::read_linux_proxy()
    }
    #[cfg(target_os = "macos")]
    {
        macos::read_macos_proxy()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        ProxySnapshot::direct()
    }
}

/// 实时探测：启动 env 有代理 URL 时恒用之（用户显式意图），否则读 OS 系统代理。
pub fn probe_system_proxy() -> ProxySnapshot {
    let env = initial_env_proxy();
    if env.has_proxy() {
        return env.clone();
    }
    probe_os_proxy()
}

struct ProxyCache {
    android: Option<android::Route>,
    probed_at: Option<Instant>,
    snap: Option<ProxySnapshot>,
    /// 后台重探在途（同一时刻至多一个探测线程）。
    refreshing: bool,
}

impl ProxyCache {
    const fn empty() -> Self {
        Self {
            android: None,
            probed_at: None,
            snap: None,
            refreshing: false,
        }
    }
}

fn lock_cache(cache: &Mutex<ProxyCache>) -> std::sync::MutexGuard<'_, ProxyCache> {
    match cache.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

enum CacheRead {
    Fresh(ProxySnapshot),
    /// 过期快照照常返回；`spawn_refresh` 为真时由调用方发起后台重探（已置在途标记）。
    Stale {
        snap: ProxySnapshot,
        spawn_refresh: bool,
    },
    Empty,
}

/// 读缓存（只持锁做内存读写，绝不在锁内探测）。
fn read_cache(cache: &Mutex<ProxyCache>, now: Instant) -> CacheRead {
    let mut g = lock_cache(cache);
    if let Some(route) = &g.android {
        return CacheRead::Fresh(route.snapshot.clone());
    }
    let Some(snap) = g.snap.clone() else {
        return CacheRead::Empty;
    };
    let fresh = g
        .probed_at
        .is_some_and(|at| now.duration_since(at) < Duration::from_millis(PROXY_CACHE_TTL_MS));
    if fresh {
        return CacheRead::Fresh(snap);
    }
    let spawn_refresh = !g.refreshing;
    g.refreshing = true;
    CacheRead::Stale {
        snap,
        spawn_refresh,
    }
}

fn log_proxy_change(previous: &ProxySnapshot, next: &ProxySnapshot) {
    let mut event = crate::z_log::WideEvent::new("network", "proxy changed");
    event
        .field("from", previous.summary())
        .field("to", next.summary());
    event.info();
}

/// 写入探测结果并清在途标记；返回代理签名是否相对上一快照变化（变化时记一行 `proxy changed`）。
fn store_probe(cache: &Mutex<ProxyCache>, fresh: ProxySnapshot) -> bool {
    let mut g = lock_cache(cache);
    if g.android.is_some() {
        return false;
    }
    let changed = g
        .snap
        .as_ref()
        .is_some_and(|prev| prev.signature(&[]) != fresh.signature(&[]));
    if changed {
        if let Some(prev) = g.snap.as_ref() {
            log_proxy_change(prev, &fresh);
        }
    }
    g.probed_at = Some(Instant::now());
    g.snap = Some(fresh);
    g.refreshing = false;
    changed
}

/// The hot route, error coalescing and scheduler belong to one Core.
pub struct ProxyMonitor {
    cache: Mutex<ProxyCache>,
    io: Mutex<()>,
    retry: Arc<ErrorFlight>,
    runtime: Option<(tokio::runtime::Handle, Arc<crate::lifecycle::RuntimeTasks>)>,
    probe: Arc<dyn Fn() -> ProxySnapshot + Send + Sync>,
}

impl Default for ProxyMonitor {
    fn default() -> Self {
        Self {
            cache: Mutex::new(ProxyCache::empty()),
            io: Mutex::new(()),
            retry: Arc::default(),
            runtime: None,
            probe: Arc::new(probe_system_proxy),
        }
    }
}

impl ProxyMonitor {
    pub(crate) fn with_runtime(
        handle: tokio::runtime::Handle,
        tasks: Arc<crate::lifecycle::RuntimeTasks>,
    ) -> Self {
        Self {
            runtime: Some((handle, tasks)),
            ..Self::default()
        }
    }

    pub(crate) fn capture_startup(self: &Arc<Self>, warm: bool) -> String {
        let env = initial_env_proxy();
        if let Some(s) = lock_cache(&self.cache).snap.as_ref() {
            return s.summary();
        }
        if env.has_proxy() {
            store_probe(&self.cache, env.clone());
            return env.summary();
        }
        if warm {
            if let Some((handle, tasks)) = self.runtime.as_ref() {
                let this = self.clone();
                tasks.spawn_blocking_background(handle, move || this.cold());
            }
        }
        "pending".into()
    }

    fn cold(&self) -> ProxySnapshot {
        let _io = self.io.lock().unwrap_or_else(|e| e.into_inner());
        let cache = lock_cache(&self.cache);
        if let Some(route) = &cache.android {
            return route.snapshot.clone();
        }
        if let Some(s) = cache.snap.clone() {
            return s;
        }
        drop(cache);
        let fresh = (self.probe)();
        store_probe(&self.cache, fresh.clone());
        fresh
    }

    fn spawn_refresh(self: &Arc<Self>) {
        struct Reset(Arc<ProxyMonitor>);
        impl Drop for Reset {
            fn drop(&mut self) {
                lock_cache(&self.0.cache).refreshing = false;
            }
        }
        let reset = Reset(self.clone());
        let refresh = move || {
            let this = &reset.0;
            let _io = this.io.lock().unwrap_or_else(|e| e.into_inner());
            let needs_refresh = lock_cache(&this.cache)
                .probed_at
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(PROXY_CACHE_TTL_MS));
            if needs_refresh {
                store_probe(&this.cache, (this.probe)());
            }
            drop(_io);
            drop(reset);
        };
        if let Some((handle, tasks)) = self.runtime.as_ref() {
            // A rejected/cancelled task drops the reset guard without I/O.
            tasks.spawn_blocking_background(handle, refresh);
        } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(refresh);
        }
    }

    pub(crate) fn snapshot(self: &Arc<Self>) -> ProxySnapshot {
        match read_cache(&self.cache, Instant::now()) {
            CacheRead::Fresh(snap) => snap,
            CacheRead::Stale {
                snap,
                spawn_refresh,
            } => {
                if spawn_refresh {
                    self.spawn_refresh();
                }
                snap
            }
            CacheRead::Empty => self.cold(),
        }
    }

    fn invalidate(&self) {
        lock_cache(&self.cache).probed_at = None;
    }

    async fn refresh_after_error(self: &Arc<Self>) -> bool {
        // Android is push-driven. An in-flight GET may still hold a client
        // from before the callback. Reacquire the current pool on D7 retry
        // (a lookup hit when the default network is unchanged).
        if lock_cache(&self.cache).android.is_some() {
            return true;
        }
        let this = self.clone();
        self.retry
            .run_in(self.runtime.as_ref(), move || {
                let _io = this.io.lock().unwrap_or_else(|e| e.into_inner());
                store_probe(&this.cache, (this.probe)())
            })
            .await
    }

    fn note_timeout(&self) {
        let last = self.retry.result.lock().unwrap_or_else(|e| e.into_inner());
        if !self.retry.busy.load(Ordering::Acquire)
            && !last.is_some_and(|(t, _)| t.elapsed() < Duration::from_secs(2))
        {
            self.invalidate();
        }
    }
}

pub fn current_proxy_snapshot() -> ProxySnapshot {
    crate::context::NetContext::current().proxy.snapshot()
}

pub fn invalidate_proxy_snapshot() {
    crate::context::NetContext::current().proxy.invalidate();
}

#[derive(Default)]
struct ErrorFlight {
    busy: AtomicBool,
    result: Mutex<Option<(Instant, bool)>>,
    done: tokio::sync::Notify,
}
impl ErrorFlight {
    #[cfg(test)]
    async fn run(self: &Arc<Self>, probe: impl FnOnce() -> bool + Send + 'static) -> bool {
        self.run_in(None, probe).await
    }

    async fn run_in(
        self: &Arc<Self>,
        runtime: Option<&(tokio::runtime::Handle, Arc<crate::lifecycle::RuntimeTasks>)>,
        probe: impl FnOnce() -> bool + Send + 'static,
    ) -> bool {
        loop {
            let done = self.done.notified();
            tokio::pin!(done);
            done.as_mut().enable();
            {
                let last = self.result.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((_, changed)) =
                    last.filter(|(at, _)| at.elapsed() < Duration::from_secs(2))
                {
                    return changed;
                }
                if self
                    .busy
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    break;
                }
            }
            done.await;
        }
        struct Finish(Arc<ErrorFlight>);
        impl Drop for Finish {
            fn drop(&mut self) {
                self.0.busy.store(false, Ordering::Release);
                self.0.done.notify_waiters();
            }
        }
        let guard = Finish(self.clone());
        let work = move || {
            let changed = probe();
            *guard.0.result.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((Instant::now(), changed));
            drop(guard);
            changed
        };
        if let Some((handle, tasks)) = runtime {
            match tasks.spawn_blocking_background(handle, work) {
                Some(join) => join.await.ok().flatten().unwrap_or(false),
                None => false,
            }
        } else {
            tokio::task::spawn_blocking(work).await.unwrap_or(false)
        }
    }
}

/// Concurrent transport errors share one retry probe only within their owner.
pub async fn refresh_after_transport_error() -> bool {
    crate::context::NetContext::current()
        .proxy
        .refresh_after_error()
        .await
}

/// 合并 `no_proxy`：启动 env `NO_PROXY` + 快照绕过列表 + 默认豁免 + `extra_hosts`，
/// 大小写不敏感去重，保留首次出现顺序。
pub fn merged_no_proxy_for(snap: &ProxySnapshot, extra_hosts: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push = |s: &str| {
        let t = s.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("unknown") {
            return;
        }
        if seen.insert(t.to_ascii_lowercase()) {
            out.push(t.to_string());
        }
    };
    for e in &initial_env_proxy().no_proxy_entries {
        push(e);
    }
    for e in &snap.no_proxy_entries {
        push(e);
    }
    for e in default_no_proxy_entries() {
        push(&e);
    }
    for e in extra_hosts {
        push(e);
    }
    out.join(",")
}

/// 按快照挂载代理（直连快照显式禁用 reqwest 自动读取系统代理，有代理时逐 scheme 挂载并附加 `NoProxy`）。
pub fn apply_proxy_snapshot(
    builder: ClientBuilder,
    snap: &ProxySnapshot,
    extra_hosts: &[String],
) -> ClientBuilder {
    // 先关闭自动系统代理：即便下方某 scheme 代理 URL 非法被跳过，也不回落读取 OS 配置。
    let mut builder = builder.no_proxy();
    if !snap.has_proxy() {
        return builder;
    }
    let no_proxy = NoProxy::from_string(&merged_no_proxy_for(snap, extra_hosts));
    if let Some(url) = snap.http_effective() {
        match Proxy::http(url.trim()) {
            Ok(p) => builder = builder.proxy(p.no_proxy(no_proxy.clone())),
            Err(e) => log::warn!(
                target: "network",
                "proxy http invalid source={} reason={}",
                snap.source,
                crate::log_support::short_reason(&e.to_string())
            ),
        }
    }
    if let Some(url) = snap.https_effective() {
        // http/https 同值时仍需双挂载（`Proxy::http` 只拦截 http，`Proxy::https` 只拦截 https）。
        match Proxy::https(url.trim()) {
            Ok(p) => builder = builder.proxy(p.no_proxy(no_proxy.clone())),
            Err(e) => log::warn!(
                target: "network",
                "proxy https invalid source={} reason={}",
                snap.source,
                crate::log_support::short_reason(&e.to_string())
            ),
        }
    }
    builder
}

/// 兜底也严格采用已选定的路由；失败时返回错误，不回退到隐式代理或直连。
pub fn fallback_client(
    snap: &ProxySnapshot,
    extra_hosts: &[String],
) -> Result<reqwest::Client, String> {
    apply_proxy_snapshot(
        reqwest::Client::builder()
            .connect_timeout(crate::config::connect_timeout())
            .timeout(crate::client_registry::api_request_timeout()),
        snap,
        extra_hosts,
    )
    .build()
    .map_err(|e| e.to_string())
}

/// 传输层错误记账：连接失败或超时即失效快照，下一次取池时重探系统代理。
pub fn note_transport_error(e: &reqwest::Error) {
    if e.is_connect() || e.is_timeout() {
        note_timeout();
    }
}

pub(crate) fn note_timeout() {
    crate::context::NetContext::current().proxy.note_timeout();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{proxied_snapshot, serve, Reply};

    #[tokio::test]
    async fn one_monitor_retries_without_invalidating_its_peer() {
        use std::sync::atomic::AtomicUsize;
        let a_calls = Arc::new(AtomicUsize::new(0));
        let b_calls = Arc::new(AtomicUsize::new(0));
        let make = |calls: Arc<AtomicUsize>, ports: [u16; 2]| {
            Arc::new(ProxyMonitor {
                probe: Arc::new(move || {
                    let pos = calls.fetch_add(1, Ordering::SeqCst).min(1);
                    proxied(&format!("http://127.0.0.1:{}", ports[pos]))
                }),
                ..ProxyMonitor::default()
            })
        };
        let a = make(a_calls.clone(), [1101, 1102]);
        let b = make(b_calls.clone(), [2201, 2202]);
        assert!(a.snapshot().http_effective().unwrap().ends_with(":1101"));
        assert!(b.snapshot().http_effective().unwrap().ends_with(":2201"));
        a.invalidate();
        let (owner, waiter) = tokio::join!(a.refresh_after_error(), a.refresh_after_error());
        assert!(owner && waiter);
        assert!(a.snapshot().http_effective().unwrap().ends_with(":1102"));
        assert!(b.snapshot().http_effective().unwrap().ends_with(":2201"));
        assert_eq!(a_calls.load(Ordering::SeqCst), 2);
        assert_eq!(b_calls.load(Ordering::SeqCst), 1);
    }

    fn proxied(url: &str) -> ProxySnapshot {
        ProxySnapshot {
            no_proxy_entries: vec![".corp.local".to_string()],
            ..proxied_snapshot(url)
        }
    }

    #[test]
    fn test_merged_no_proxy_contains_defaults() {
        let merged = merged_no_proxy_for(&ProxySnapshot::direct(), &[]);
        let lower = merged.to_ascii_lowercase();
        let mirror_host = default_mirror_host().to_ascii_lowercase();
        assert!(lower.contains(&mirror_host), "merged={}", merged);
        assert!(lower.contains("localhost"), "merged={}", merged);
        assert!(lower.contains("127.0.0.1"), "merged={}", merged);
    }

    #[test]
    fn test_default_no_proxy_excludes_trend_host() {
        // 趋势源直连优先、失败经系统代理回退：不得出现在全局默认豁免中。
        let active_trend = trend_host();
        assert!(!default_no_proxy_entries()
            .iter()
            .any(|e| e.eq_ignore_ascii_case(&active_trend)));
    }

    #[test]
    fn test_merged_no_proxy_extra_snapshot_and_dedup() {
        let mirror_host = default_mirror_host();
        let mirror_lower = mirror_host.to_ascii_lowercase();
        let extra = vec![
            "Mirror.Example.COM".to_string(),
            mirror_host.to_ascii_uppercase(),
        ];
        let merged = merged_no_proxy_for(&proxied("http://127.0.0.1:7890"), &extra);
        let lower = merged.to_ascii_lowercase();
        assert!(lower.contains("mirror.example.com"), "merged={}", merged);
        assert!(lower.contains(".corp.local"), "merged={}", merged);
        assert_eq!(lower.matches(&mirror_lower).count(), 1, "merged={}", merged);
        // 空/unknown 豁免不入列。
        let merged2 = merged_no_proxy_for(
            &ProxySnapshot::direct(),
            &["".to_string(), "unknown".to_string()],
        );
        assert!(!merged2.to_ascii_lowercase().contains("unknown"));
    }

    #[test]
    fn test_snapshot_has_proxy_summary_and_fallback_to_all() {
        let d = ProxySnapshot::direct();
        assert!(!d.has_proxy());
        assert_eq!(d.summary(), "none");

        let s = proxied("http://user:pass@127.0.0.1:7890");
        assert!(s.has_proxy());
        // 摘要只含 host，不含凭证。
        assert_eq!(s.summary(), "win(127.0.0.1)");

        let socks_only = ProxySnapshot {
            all: Some("socks5h://127.0.0.1:7891".to_string()),
            source: ProxySource::MacOs,
            ..ProxySnapshot::default()
        };
        assert_eq!(
            socks_only.http_effective(),
            Some("socks5h://127.0.0.1:7891")
        );
        assert_eq!(
            socks_only.https_effective(),
            Some("socks5h://127.0.0.1:7891")
        );
        assert!(socks_only.has_proxy());
    }

    #[test]
    fn test_signature_is_deterministic_and_sensitive() {
        let a = proxied("http://127.0.0.1:7890");
        let b = proxied("http://127.0.0.1:7890");
        assert_eq!(a.signature(&[]), b.signature(&[]));
        assert_ne!(
            a.signature(&[]),
            proxied("http://127.0.0.1:7891").signature(&[])
        );
        assert_ne!(a.signature(&[]), ProxySnapshot::direct().signature(&[]));
        assert_ne!(
            a.signature(&[]),
            a.signature(&["mirror.example.com".to_string()])
        );
    }

    #[test]
    fn test_normalize_bypass_entry() {
        assert_eq!(
            normalize_bypass_entry("*.corp.local"),
            Some(".corp.local".to_string())
        );
        assert_eq!(
            normalize_bypass_entry(" example.com "),
            Some("example.com".to_string())
        );
        assert_eq!(normalize_bypass_entry("*"), Some("*".to_string()));
        assert_eq!(normalize_bypass_entry("192.168.*"), None);
        assert_eq!(normalize_bypass_entry("10.*.0.1"), None);
        assert_eq!(normalize_bypass_entry(""), None);
        assert_eq!(normalize_bypass_entry("   "), None);
    }

    #[tokio::test]
    async fn test_apply_proxy_snapshot_direct_disables_system_proxy() {
        // 直连快照必须直达目标服务器，不回落系统/env 代理。
        let server = serve(|_| Reply::ok("ok")).await;
        let client = apply_proxy_snapshot(
            reqwest::Client::builder().timeout(Duration::from_secs(5)),
            &ProxySnapshot::direct(),
            &[],
        )
        .build()
        .unwrap();
        let body = client
            .get(format!("{}/", server.base))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(body, "ok");
    }

    #[tokio::test]
    async fn test_apply_proxy_snapshot_routes_through_proxy_except_no_proxy() {
        // 「代理」服务器收到绝对 URI 请求即证明经代理转发；目标 host 不可达。
        let proxy = serve(|req| {
            if req.starts_with("GET http://example.invalid/") {
                Reply::ok("via-proxy")
            } else {
                Reply::ok("unexpected")
            }
        })
        .await;
        let snap = proxied_snapshot(&proxy.base);
        let client = apply_proxy_snapshot(
            reqwest::Client::builder().timeout(Duration::from_secs(5)),
            &snap,
            &[],
        )
        .build()
        .unwrap();
        let body = client
            .get("http://example.invalid/x")
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(body, "via-proxy");
    }

    #[tokio::test]
    async fn twenty_transport_errors_share_one_probe_and_cooldown() {
        let flight = Arc::new(ErrorFlight::default());
        let probes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let barrier = Arc::new(tokio::sync::Barrier::new(20));
        let mut jobs = Vec::new();
        for _ in 0..20 {
            let (f, n, b) = (flight.clone(), probes.clone(), barrier.clone());
            jobs.push(tokio::spawn(async move {
                b.wait().await;
                f.run(move || {
                    n.fetch_add(1, Ordering::SeqCst);
                    true
                })
                .await
            }));
        }
        for j in jobs {
            assert!(j.await.unwrap());
        }
        assert!(flight.run(|| panic!("cooldown")).await);
        assert_eq!(probes.load(Ordering::SeqCst), 1);
        *flight.result.lock().unwrap() = Some((Instant::now() - Duration::from_secs(3), true));
        assert!(!flight.run(|| false).await);
    }

    #[tokio::test]
    async fn test_current_snapshot_cached_and_invalidated() {
        let a = current_proxy_snapshot();
        let b = current_proxy_snapshot();
        assert_eq!(a, b);
        invalidate_proxy_snapshot();
        // 失效后仍立即返回（旧快照 + 后台重探），不阻塞、不死锁。
        let _ = current_proxy_snapshot();
        // 测试期 OS 配置不变：立即重探签名不变。
        assert!(!refresh_after_transport_error().await);
    }

    #[test]
    fn test_cache_read_is_stale_while_revalidate_and_store_detects_change() {
        let cache = Mutex::new(ProxyCache::empty());
        let t0 = Instant::now();
        assert!(matches!(read_cache(&cache, t0), CacheRead::Empty));

        let proxied = proxied_snapshot("http://127.0.0.1:7890");
        // 首次写入不算变化；同签名不算变化；签名变化才算。
        assert!(!store_probe(&cache, ProxySnapshot::direct()));
        assert!(!store_probe(&cache, ProxySnapshot::direct()));
        assert!(matches!(
            read_cache(&cache, Instant::now()),
            CacheRead::Fresh(_)
        ));

        // 过期：返回旧快照，仅第一个读者负责发起后台重探。
        let later = Instant::now() + Duration::from_millis(PROXY_CACHE_TTL_MS + 1);
        match read_cache(&cache, later) {
            CacheRead::Stale {
                snap,
                spawn_refresh,
            } => {
                assert_eq!(snap, ProxySnapshot::direct());
                assert!(spawn_refresh);
            }
            _ => panic!("expected stale"),
        }
        assert!(matches!(
            read_cache(&cache, later),
            CacheRead::Stale {
                spawn_refresh: false,
                ..
            }
        ));
        assert!(store_probe(&cache, proxied.clone()));
        match read_cache(&cache, Instant::now()) {
            CacheRead::Fresh(s) => assert_eq!(s, proxied),
            _ => panic!("expected fresh"),
        }
    }

    #[test]
    fn test_host_of_url_masks_query() {
        let h = host_of_url("https://gh-proxy.com/https://github.com/o/r?token=secret");
        assert_eq!(h.as_deref(), Some("gh-proxy.com"));
        assert_eq!(host_of_url(""), None);
    }

    #[test]
    fn test_proxy_hosts_for_single_source() {
        assert_eq!(
            proxy_hosts_for("https://gh-proxy.com/https://github.com/o/r"),
            vec!["gh-proxy.com".to_string()]
        );
        assert!(proxy_hosts_for("").is_empty());
        assert!(proxy_hosts_for("   ").is_empty());
    }

    #[test]
    fn test_normalize_single_proxy_addr_shared() {
        assert_eq!(
            normalize_single_proxy_addr("127.0.0.1:7890"),
            Some("http://127.0.0.1:7890".to_string())
        );
        assert_eq!(
            normalize_single_proxy_addr("socks5h://127.0.0.1:7890"),
            Some("socks5h://127.0.0.1:7890".to_string())
        );
        assert_eq!(
            normalize_single_proxy_addr("user:pass@127.0.0.1:7890"),
            Some("http://user:pass@127.0.0.1:7890".to_string())
        );
        assert_eq!(normalize_single_proxy_addr(""), None);
        assert_eq!(normalize_single_proxy_addr("notaproxy"), None);
        assert_eq!(normalize_single_proxy_addr("socks4junk"), None);
        assert_eq!(
            normalize_single_proxy_addr("socks4a://127.0.0.1:7890"),
            Some("socks4a://127.0.0.1:7890".to_string())
        );
    }
}
