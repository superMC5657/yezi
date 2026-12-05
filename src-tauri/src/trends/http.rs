use super::models::{TrendErrorKind, TrendFetchError};
use crate::AppState;

/// 趋势榜单抓取白名单：仅允许 GitHub 官方域及 `[trends].doforce_url` 主机，防 SSRF。
const TRENDS_GITHUB_HOSTS: [&str; 2] = ["github.com", "api.github.com"];

/// doforce 直连首跳超时（短超时，失败即交给系统代理重试）。
const TREND_DIRECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// doforce 经系统代理重试超时。
const TREND_PROXY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(6);
/// 429 单次重试最大等待毫秒数。
pub(crate) const DOFORCE_RETRY_MAX_WAIT_MS: u64 = 60_000;
/// 429 未携带可用 `Retry-After` 时的默认等待毫秒数。
pub(crate) const DOFORCE_RETRY_DEFAULT_WAIT_MS: u64 = 5_000;
/// 单次响应体读取上限（2 MiB）。
const MAX_TRENDS_BYTES: usize = 2 * 1024 * 1024;

pub(crate) fn check_trends_text_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw).map_err(|_| "trends: bad url".to_string())?;
    if url.scheme() != "https" {
        return Err("trends: only https allowed".to_string());
    }
    let trend_host = crate::proxy::trend_host();
    let ok = url
        .host_str()
        .map(|h| {
            let lower = h.to_ascii_lowercase();
            TRENDS_GITHUB_HOSTS.contains(&lower.as_str()) || lower.eq_ignore_ascii_case(&trend_host)
        })
        .unwrap_or(false);
    if !ok {
        return Err("trends: host not allowlisted".to_string());
    }
    Ok(url)
}

/// 截断体解码：首块截断点落在多字节字符中间时，回退到 `valid_up_to()` 边界，
/// 返回已完整的文本前缀；完整体的非法 UTF-8 不在此处理。
pub(crate) fn decode_truncated_utf8(buf: Vec<u8>) -> String {
    match String::from_utf8(buf) {
        Ok(text) => text,
        Err(e) => {
            let valid = e.utf8_error().valid_up_to();
            let mut bytes = e.into_bytes();
            bytes.truncate(valid);
            String::from_utf8(bytes).unwrap_or_default()
        }
    }
}

/// 构造 `[trends]` 告警宽事件的公共骨架；经系统代理回退的请求附 `via=proxy`。
fn trends_warn_event(
    action: &str,
    host: &str,
    path: &str,
    via: TrendVia,
    started: std::time::Instant,
) -> crate::z_log::WideEvent {
    let mut ev = crate::z_log::WideEvent::new("trends", action).with_started(started);
    ev.field("host", host).dev("path", path);
    if via == TrendVia::Proxy {
        ev.field("via", via);
    }
    ev
}

/// doforce 直连 Client：将 `[trends].doforce_url` 对应 host 纳入 per-client `no_proxy`，无任何认证头。
fn trend_direct_client() -> reqwest::Client {
    static SLOT: crate::proxy::ClientSlot = crate::proxy::ClientSlot::new();
    let snap = crate::proxy::current_proxy_snapshot();
    let extra = [crate::proxy::trend_host()];
    SLOT.get_or_build(&snap.signature(&extra), || {
        let builder = reqwest::Client::builder()
            .connect_timeout(TREND_DIRECT_TIMEOUT)
            .timeout(TREND_DIRECT_TIMEOUT)
            .user_agent(crate::forge::http::BROWSER_UA_VALUE);
        crate::proxy::apply_proxy_snapshot(builder, &snap, &extra)
            .build()
            .map_err(|e| e.to_string())
    })
    .unwrap_or_else(|_| {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(TREND_DIRECT_TIMEOUT)
            .build()
            .unwrap_or_default()
    })
}

/// 趋势抓取实际走的通道（日志 `via` 字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrendVia {
    Direct,
    Proxy,
}

impl std::fmt::Display for TrendVia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TrendVia::Direct => "direct",
            TrendVia::Proxy => "proxy",
        })
    }
}

pub(crate) enum TrendSend {
    Resp(reqwest::Response),
    Timeout,
    Failed(reqwest::Error),
}

impl TrendSend {
    /// 直连首跳是否应交给系统代理重试：超时、传输错误或 5xx；2xx 与 4xx（含 429）不重试。
    fn should_fallback(&self) -> bool {
        match self {
            TrendSend::Resp(r) => r.status().is_server_error(),
            TrendSend::Timeout | TrendSend::Failed(_) => true,
        }
    }
}

fn is_github_api_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("api.github.com")
}

/// 判定趋势请求响应是否应触发 GitHub OAuth 401 失效通知：
/// 仅针对携带认证头的 `api.github.com` 401 响应，匿名请求与非 API 主机永不误报。
pub(crate) fn should_notify_trends_auth_expired(is_api: bool, has_auth: bool, status: u16) -> bool {
    is_api && has_auth && status == 401
}

/// 趋势抓取附加请求头：仅 `api.github.com` 带 GitHub API 预设头（含 Token，若有）；其余主机为空。
pub(crate) fn trends_auth_headers(host: &str, token: Option<&str>) -> reqwest::header::HeaderMap {
    if is_github_api_host(host) {
        let mut h = crate::github::http::token_headers(token);
        h.remove(reqwest::header::USER_AGENT);
        h
    } else {
        reqwest::header::HeaderMap::new()
    }
}

async fn send_trends_once(
    client: &reqwest::Client,
    url: &reqwest::Url,
    timeout: std::time::Duration,
) -> TrendSend {
    send_trends_once_with(client, url, &reqwest::header::HeaderMap::new(), timeout).await
}

async fn send_trends_once_with(
    client: &reqwest::Client,
    url: &reqwest::Url,
    extra_headers: &reqwest::header::HeaderMap,
    timeout: std::time::Duration,
) -> TrendSend {
    let send_fut = client
        .get(url.clone())
        .headers(extra_headers.clone())
        .header("User-Agent", crate::forge::http::BROWSER_UA_VALUE)
        .send();
    match tokio::time::timeout(timeout, send_fut).await {
        Err(_) => TrendSend::Timeout,
        Ok(Err(e)) => TrendSend::Failed(e),
        Ok(Ok(resp)) => TrendSend::Resp(resp),
    }
}

/// 直连优先、可选代理回退：`proxied` 为 `Some` 且首跳应回退时重试一次，返回 `(结果, via)`。
pub(crate) async fn send_direct_first(
    direct: &reqwest::Client,
    proxied: Option<&reqwest::Client>,
    url: &reqwest::Url,
    direct_timeout: std::time::Duration,
    proxy_timeout: std::time::Duration,
) -> (TrendSend, TrendVia) {
    let first = send_trends_once(direct, url, direct_timeout).await;
    match proxied {
        Some(client) if first.should_fallback() => (
            send_trends_once(client, url, proxy_timeout).await,
            TrendVia::Proxy,
        ),
        _ => (first, TrendVia::Direct),
    }
}

/// 解析 `Retry-After` 等待毫秒数：支持纯秒数或 RFC 2822 HTTP-date。
pub(crate) fn parse_retry_after_ms(raw: Option<&str>) -> Option<u64> {
    let t = raw?.trim();
    if t.is_empty() {
        return None;
    }
    if t.bytes().all(|b| b.is_ascii_digit()) {
        return t.parse::<u64>().ok().map(|s| s.saturating_mul(1000));
    }
    if let Ok(dt) = time::OffsetDateTime::parse(t, &time::format_description::well_known::Rfc2822) {
        let now = time::OffsetDateTime::now_utc();
        let diff = dt - now;
        let ms = diff.whole_milliseconds();
        return Some(if ms <= 0 { 0 } else { ms as u64 });
    }
    None
}

/// 解析 429 响应允许的重试等待时间（超出上限返回 `None` 不重试，缺失返回默认等待）。
pub(crate) fn resolve_retry_after_delay_ms(raw: Option<&str>) -> Option<u64> {
    let wait = parse_retry_after_ms(raw).unwrap_or(DOFORCE_RETRY_DEFAULT_WAIT_MS);
    if wait > DOFORCE_RETRY_MAX_WAIT_MS {
        return None;
    }
    Some(wait)
}

/// 抓取趋势源文本（仅允许白名单主机，doforce 走直连优先+系统代理回退）。
pub(crate) async fn fetch_trends_text(
    state: &AppState,
    raw_url: &str,
) -> Result<String, TrendFetchError> {
    let start = std::time::Instant::now();
    let parsed = check_trends_text_url(raw_url).map_err(|reason| {
        let mut ev = crate::z_log::WideEvent::new("trends", "fetch rejected").with_started(start);
        ev.field("reason", &reason);
        ev.warn();
        TrendFetchError {
            kind: TrendErrorKind::Unavailable,
            status: None,
            retry_after_ms: None,
            message: reason,
        }
    })?;

    let host = parsed.host_str().unwrap_or("?").to_string();
    let path = parsed.path().to_string();

    let (outcome, via) = if host.eq_ignore_ascii_case(&crate::proxy::trend_host()) {
        let proxied = crate::proxy::current_proxy_snapshot()
            .has_proxy()
            .then(crate::shared_http_client);
        send_direct_first(
            &trend_direct_client(),
            proxied.as_ref(),
            &parsed,
            TREND_DIRECT_TIMEOUT,
            TREND_PROXY_TIMEOUT,
        )
        .await
    } else {
        let is_api = is_github_api_host(&host);
        let token = if is_api {
            crate::commands::resolve_active_github_token(state)
        } else {
            None
        };
        let auth = trends_auth_headers(&host, token.as_deref());
        let has_auth = auth.contains_key(reqwest::header::AUTHORIZATION);
        let outcome = send_trends_once_with(
            &crate::shared_http_client(),
            &parsed,
            &auth,
            std::time::Duration::from_secs(10),
        )
        .await;
        if is_api {
            if let TrendSend::Resp(ref resp) = outcome {
                crate::notify_rate_limit("github.com", resp.headers());
                if should_notify_trends_auth_expired(is_api, has_auth, resp.status().as_u16()) {
                    crate::check_auth_expired(401, "github.com");
                }
            }
        }
        (outcome, TrendVia::Direct)
    };

    let resp = match outcome {
        TrendSend::Timeout => {
            trends_warn_event("fetch timeout", &host, &path, via, start).warn();
            return Err(TrendFetchError {
                kind: TrendErrorKind::Timeout,
                status: None,
                retry_after_ms: None,
                message: "trends: request timeout: timeout".to_string(),
            });
        }
        TrendSend::Failed(e) => {
            let reason = crate::log_support::http_err_reason(&e);
            let is_timeout = e.is_timeout();
            let action = if is_timeout {
                "fetch timeout"
            } else {
                "fetch failed"
            };
            let mut ev = trends_warn_event(action, &host, &path, via, start);
            ev.field("reason", &reason);
            ev.warn();
            return Err(TrendFetchError {
                kind: if is_timeout {
                    TrendErrorKind::Timeout
                } else {
                    TrendErrorKind::Network
                },
                status: None,
                retry_after_ms: None,
                message: if is_timeout {
                    format!("trends: request timeout: {}", reason)
                } else {
                    format!("trends: network error: {}", reason)
                },
            });
        }
        TrendSend::Resp(resp) => resp,
    };

    let status = resp.status();
    if !status.is_success() {
        let code = status.as_u16();
        if code == 429 {
            let raw_retry_after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .trim()
                .to_string();
            let delay_ms = resolve_retry_after_delay_ms(if raw_retry_after.is_empty() {
                None
            } else {
                Some(&raw_retry_after)
            });
            let mut ev = trends_warn_event("fetch rate-limited", &host, &path, via, start);
            ev.field("status", 429)
                .field_opt("retry_after_ms", delay_ms);
            if delay_ms.is_none() && !raw_retry_after.is_empty() {
                ev.dev("retry_after", &raw_retry_after);
            }
            ev.warn();
            return Err(TrendFetchError {
                kind: TrendErrorKind::RateLimited,
                status: Some(429),
                retry_after_ms: delay_ms,
                message: "trends: upstream status 429".to_string(),
            });
        }
        let kind = if code == 403 {
            TrendErrorKind::RateLimited
        } else {
            TrendErrorKind::Unavailable
        };
        let mut ev = trends_warn_event("fetch failed", &host, &path, via, start);
        ev.field("status", code);
        ev.warn();
        return Err(TrendFetchError {
            kind,
            status: Some(code),
            retry_after_ms: None,
            message: format!("trends: upstream status {}", code),
        });
    }

    use futures_util::StreamExt;
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut truncated = false;
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| {
            let reason = crate::log_support::short_reason(&e.to_string());
            let mut ev = trends_warn_event("read failed", &host, &path, via, start);
            ev.field("reason", &reason);
            ev.warn();
            TrendFetchError {
                kind: TrendErrorKind::Network,
                status: None,
                retry_after_ms: None,
                message: format!("trends: read body failed: {}", reason),
            }
        })?;
        let remaining = MAX_TRENDS_BYTES - buf.len();
        if chunk.len() > remaining {
            buf.extend_from_slice(&chunk[..remaining]);
            truncated = true;
            break;
        }
        buf.extend_from_slice(&chunk);
    }

    if truncated {
        let mut ev = trends_warn_event("body truncated", &host, &path, via, start);
        ev.field("bytes", buf.len());
        ev.warn();
    }

    let body = if truncated {
        decode_truncated_utf8(buf)
    } else {
        String::from_utf8(buf).map_err(|e| {
            let reason = crate::log_support::short_reason(&e.to_string());
            let mut ev = trends_warn_event("decode failed", &host, &path, via, start);
            ev.field("reason", &reason);
            ev.warn();
            TrendFetchError {
                kind: TrendErrorKind::Unavailable,
                status: None,
                retry_after_ms: None,
                message: format!("trends: read body failed: {}", reason),
            }
        })?
    };

    if via == TrendVia::Proxy && !truncated {
        let mut ev = crate::z_log::WideEvent::new("trends", "fetch ok").with_started(start);
        ev.field("host", &host)
            .field("via", via)
            .field("bytes", body.len())
            .dev("path", &path);
        ev.info();
    }
    Ok(body)
}
