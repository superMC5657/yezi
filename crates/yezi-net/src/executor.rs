//! Short HTTP requests. Large installer downloads deliberately do not enter this executor.
use crate::client_registry::{self, PoolKind};
use futures_util::StreamExt;
use reqwest::{header::HeaderMap, Client, RequestBuilder, Response, StatusCode, Url};
use serde::de::DeserializeOwned;
use std::{future::Future, time::Duration};
use tokio::time::{timeout, timeout_at, Instant};

pub const MAX_API_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;
const RETRY_BACKOFF: [u64; 2] = [200, 800];

#[derive(Clone, Copy, Debug)]
pub enum D7Policy {
    Never,
    Get,
}

#[derive(Clone, Copy, Debug)]
pub struct HttpRequestSpec<'a> {
    pub pool: PoolKind,
    pub bypass_host: Option<&'a str>,
    pub total_timeout: Duration,
    pub max_body_bytes: usize,
    pub retry_policy: D7Policy,
    pub observe_host_quota: Option<&'a str>,
    /// Read only this many bytes of a 403 when the caller needs an error reason.
    pub forbidden_body_bytes: usize,
    pub check_401_ctx: Option<&'a str>,
}

impl HttpRequestSpec<'_> {
    pub fn api_get() -> Self {
        Self {
            pool: PoolKind::Api,
            bypass_host: None,
            total_timeout: client_registry::api_request_timeout(),
            max_body_bytes: MAX_API_BYTES,
            retry_policy: D7Policy::Get,
            observe_host_quota: None,
            forbidden_body_bytes: 0,
            check_401_ctx: None,
        }
    }
}

/// A caller can decline the body after inspecting headers, or read a bounded prefix
/// without waiting for EOF. Unlike Prefix, Truncate detects that excess data exists.
#[derive(Clone, Copy, Debug)]
pub enum BodyMode {
    Skip,
    RejectOverflow,
    Truncate,
    Prefix,
    PrefixUntil(fn(&[u8]) -> bool),
}

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("request timeout")]
    Timeout,
    #[error("response body too large")]
    TooLarge,
    #[error("{0}")]
    Transport(#[from] reqwest::Error),
    #[error("HTTP client unavailable: {0}")]
    Client(String),
}

impl HttpError {
    pub fn is_timeout(&self) -> bool {
        matches!(self, Self::Timeout) || matches!(self, Self::Transport(e) if e.is_timeout())
    }

    /// 供界面区分提示的失败原因。
    pub fn failure_kind(&self) -> yezi_model::FetchErrorKind {
        use yezi_model::FetchErrorKind::*;
        match self {
            e if e.is_timeout() => Timeout,
            Self::Transport(_) | Self::Client(_) => Network,
            _ => Unavailable,
        }
    }

    fn retry_transport(&self) -> bool {
        self.is_timeout() || matches!(self, Self::Transport(e) if e.is_connect())
    }

    fn note_transport(&self) {
        match self {
            Self::Transport(e) => crate::proxy::note_transport_error(e),
            Self::Timeout => crate::proxy::note_timeout(),
            _ => (),
        }
    }
}

#[derive(Debug)]
pub struct HttpResponse {
    status: StatusCode,
    headers: HeaderMap,
    url: Url,
    pub body: Vec<u8>,
    pub truncated: bool,
}

impl HttpResponse {
    pub fn status(&self) -> StatusCode {
        self.status
    }
    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }
    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn json<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_slice(&self.body)
    }

    pub fn text(self) -> String {
        let mime = self
            .headers
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<mime::Mime>().ok());
        let encoding = mime
            .as_ref()
            .and_then(|m| m.get_param(mime::CHARSET))
            .and_then(|charset| encoding_rs::Encoding::for_label(charset.as_str().as_bytes()))
            .unwrap_or(encoding_rs::UTF_8);
        match String::from_utf8(self.body) {
            Ok(text) if encoding == encoding_rs::UTF_8 => {
                if let Some(stripped) = text.strip_prefix('\u{feff}') {
                    stripped.to_owned()
                } else {
                    text
                }
            }
            Ok(text) => encoding.decode(text.as_bytes()).0.into_owned(),
            Err(err) => encoding.decode(err.as_bytes()).0.into_owned(),
        }
    }

    fn headers_only(resp: &Response) -> Self {
        Self {
            status: resp.status(),
            headers: resp.headers().clone(),
            url: resp.url().clone(),
            body: Vec::new(),
            truncated: false,
        }
    }
}

/// 响应头表明请求因配额被拒。
pub fn quota_refused(status: u16, headers: &HeaderMap) -> bool {
    let exhausted = headers
        .get("x-ratelimit-remaining")
        .is_some_and(|v| v == "0");
    status == 429
        || (status == 403 && (exhausted || headers.contains_key(reqwest::header::RETRY_AFTER)))
}

pub fn success_body(resp: &Response) -> BodyMode {
    if resp.status().is_success() {
        BodyMode::RejectOverflow
    } else {
        BodyMode::Skip
    }
}

pub async fn read_body(
    resp: Response,
    cap: usize,
    mode: BodyMode,
) -> Result<(Vec<u8>, bool), HttpError> {
    if matches!(mode, BodyMode::Skip)
        || (matches!(mode, BodyMode::Prefix | BodyMode::PrefixUntil(_)) && cap == 0)
    {
        return Ok((Vec::new(), false));
    }
    let len = resp.content_length();
    if matches!(mode, BodyMode::RejectOverflow) && len.is_some_and(|n| n > cap as u64) {
        return Err(HttpError::TooLarge);
    }
    let mut buf = Vec::with_capacity(len.unwrap_or(0).min(cap.min(64 * 1024) as u64) as usize);
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        let left = cap - buf.len();
        if chunk.len() > left {
            if matches!(mode, BodyMode::RejectOverflow) {
                return Err(HttpError::TooLarge);
            }
            buf.extend_from_slice(&chunk[..left]);
            return Ok((buf, true));
        }
        buf.extend_from_slice(&chunk);
        if matches!(mode, BodyMode::Prefix | BodyMode::PrefixUntil(_)) && buf.len() == cap
            || matches!(mode, BodyMode::PrefixUntil(stop) if stop(&buf))
        {
            return Ok((buf, len.is_none_or(|n| n > cap as u64)));
        }
    }
    Ok((buf, false))
}

async fn response_body(
    resp: Response,
    cap: usize,
    mode: BodyMode,
) -> Result<HttpResponse, HttpError> {
    let mut out = HttpResponse::headers_only(&resp);
    (out.body, out.truncated) = read_body(resp, cap, mode).await?;
    Ok(out)
}

/// Run an already constructed one-shot request (e.g. POST or Range) with the same
/// deadline covering connect, headers and streaming the selected body.
pub async fn send(
    request: RequestBuilder,
    budget: Duration,
    cap: usize,
    select_body: impl FnOnce(&Response) -> BodyMode,
) -> Result<HttpResponse, HttpError> {
    let result = timeout(budget, async {
        let resp = request.timeout(budget).send().await?;
        let mode = select_body(&resp);
        response_body(resp, cap, mode).await
    })
    .await
    .unwrap_or(Err(HttpError::Timeout));
    if let Err(e) = &result {
        e.note_transport();
    }
    result
}

#[derive(Debug)]
pub struct ExecutedGet {
    pub result: Result<HttpResponse, HttpError>,
    pub retries: u8,
}

pub struct HttpExecutor;

impl HttpExecutor {
    fn client_with_snapshot(
        spec: HttpRequestSpec<'_>,
        snap: &crate::proxy::ProxySnapshot,
    ) -> Result<Client, HttpError> {
        let bypass = spec.bypass_host.map(str::to_owned);
        client_registry::current()
            .client(spec.pool, snap, bypass.as_slice())
            .map_err(HttpError::Client)
    }

    pub async fn get(spec: HttpRequestSpec<'_>, url: &str, headers: &HeaderMap) -> ExecutedGet {
        match Self::client_with_snapshot(spec, &crate::proxy::current_proxy_snapshot()) {
            Ok(client) => Self::get_with_client(spec, &client, url, headers, |_| {}).await,
            Err(e) => ExecutedGet {
                result: Err(e),
                retries: 0,
            },
        }
    }

    /// Use the supplied transport until a native Android route is available.
    /// The caller may have held the client across several requests.
    pub async fn get_with_client(
        spec: HttpRequestSpec<'_>,
        initial: &Client,
        url: &str,
        headers: &HeaderMap,
        observe: impl FnMut(&Response),
    ) -> ExecutedGet {
        Self::run_get(spec, initial, url, headers, observe, |spec| async move {
            if crate::proxy::refresh_after_transport_error().await {
                Self::client_with_snapshot(spec, &crate::proxy::current_proxy_snapshot()).map(Some)
            } else {
                Ok(None)
            }
        })
        .await
    }

    async fn run_get<'a, Refresh, Refreshed>(
        spec: HttpRequestSpec<'a>,
        initial: &Client,
        url: &str,
        headers: &HeaderMap,
        mut observe: impl FnMut(&Response),
        mut refresh: Refresh,
    ) -> ExecutedGet
    where
        Refresh: FnMut(HttpRequestSpec<'a>) -> Refreshed,
        Refreshed: Future<Output = Result<Option<Client>, HttpError>>,
    {
        let now = Instant::now();
        let Some(deadline) = now.checked_add(spec.total_timeout) else {
            return ExecutedGet {
                result: Err(HttpError::Client(
                    "request deadline out of range".to_string(),
                )),
                retries: 0,
            };
        };
        let mut headers = headers.clone();
        let mut url = url.to_owned();
        if !matches!(spec.pool, PoolKind::Api | PoolKind::ForgeApiNoRedirect) {
            headers.remove(reqwest::header::AUTHORIZATION);
            headers.remove(reqwest::header::PROXY_AUTHORIZATION);
            headers.remove(reqwest::header::COOKIE);
            // Reqwest may synthesize Basic auth from URL userinfo even without headers.
            if let Ok(mut parsed) = Url::parse(&url) {
                let _ = parsed.set_username("");
                let _ = parsed.set_password(None);
                url = parsed.into();
            }
        }
        let auth_check = spec.check_401_ctx.map(|ctx| {
            (
                ctx,
                crate::signals::AuthAttempt::for_headers(None, &headers),
            )
        });
        let mut quota = spec
            .observe_host_quota
            .map(|host| crate::signals::QuotaAttempt::for_headers(None, host, &headers));
        let net = crate::context::NetContext::current();
        let mut retries = 0;
        let mut client = initial.clone();
        let result = loop {
            // A network change may arrive between detail requests or during backoff.
            // Use the same observation for the pool and the response's quota authority.
            if let Some((epoch, snapshot)) = net.proxy.android_snapshot() {
                client = match Self::client_with_snapshot(spec, &snapshot) {
                    Ok(client) => client,
                    Err(error) => break Err(error),
                };
                if let Some(attempt) = &mut quota {
                    attempt.bind_android_route(epoch);
                }
            }
            let backoff = match spec.retry_policy {
                D7Policy::Get => RETRY_BACKOFF.get(retries as usize).copied(),
                D7Policy::Never => None,
            };
            let next = timeout_at(deadline, async {
                let budget = deadline.saturating_duration_since(Instant::now());
                let quota_order = quota.as_ref().map_or(0, |attempt| attempt.order());
                let resp = client
                    .get(&url)
                    .timeout(budget)
                    .headers(headers.clone())
                    .send()
                    .await?;
                if let Some(quota) = &quota {
                    quota.observe(quota_order, resp.status().as_u16(), resp.headers());
                }
                if let Some((ctx, attempt)) = &auth_check {
                    attempt.check_401(resp.status().as_u16(), ctx);
                }
                observe(&resp);
                let status = resp.status();
                if let Some(backoff) = backoff
                    .filter(|_| status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error())
                {
                    let delay = if status == StatusCode::TOO_MANY_REQUESTS {
                        retry_after_delay_ms(resp.headers())
                    } else {
                        backoff
                    };
                    return Ok((
                        HttpResponse::headers_only(&resp),
                        Some(Duration::from_millis(delay)),
                    ));
                }
                let (limit, mode) =
                    if status == StatusCode::FORBIDDEN && spec.forbidden_body_bytes > 0 {
                        (
                            spec.forbidden_body_bytes.min(spec.max_body_bytes),
                            BodyMode::Prefix,
                        )
                    } else {
                        (spec.max_body_bytes, success_body(&resp))
                    };
                response_body(resp, limit, mode).await.map(|r| (r, None))
            })
            .await
            .unwrap_or(Err(HttpError::Timeout));
            match next {
                Ok((r, Some(delay)))
                    if delay < deadline.saturating_duration_since(Instant::now()) =>
                {
                    tokio::time::sleep(delay).await;
                    drop(r);
                }
                Ok((r, _)) => break Ok(r),
                Err(e) => {
                    e.note_transport();
                    let Some(delay) = backoff.map(Duration::from_millis).filter(|delay| {
                        e.retry_transport()
                            && *delay < deadline.saturating_duration_since(Instant::now())
                    }) else {
                        break Err(e);
                    };
                    match timeout_at(deadline, refresh(spec)).await {
                        Ok(Ok(Some(new_client))) => client = new_client,
                        Ok(Ok(None)) => (),
                        Ok(Err(e)) => break Err(e),
                        Err(_) => break Err(HttpError::Timeout),
                    }
                    if timeout_at(deadline, tokio::time::sleep(delay))
                        .await
                        .is_err()
                    {
                        break Err(HttpError::Timeout);
                    }
                }
            }
            retries += 1;
        };
        ExecutedGet { result, retries }
    }
}

/// Delta-seconds or HTTP-date. Saturate large inputs so policy can clamp or reject
/// them instead of mistaking overflow for a missing header.
pub fn parse_retry_after_ms(raw: Option<&str>) -> Option<u64> {
    parse_retry_after_at(raw, time::OffsetDateTime::now_utc())
}

fn parse_retry_after_at(raw: Option<&str>, now: time::OffsetDateTime) -> Option<u64> {
    use time::format_description::well_known::Rfc2822;
    let t = raw?.trim();
    if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
        return Some(t.parse::<u64>().unwrap_or(u64::MAX).saturating_mul(1000));
    }
    // HTTP dates use GMT, which RFC 2822 accepts as an obsolete zone.
    let dt = time::OffsetDateTime::parse(t, &Rfc2822).ok()?;
    Some((dt - now).whole_milliseconds().clamp(0, u64::MAX as i128) as u64)
}

pub(crate) fn retry_after_delay_ms(headers: &HeaderMap) -> u64 {
    parse_retry_after_ms(
        headers
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()),
    )
    .unwrap_or(5_000)
    .min(60_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn chunked_server(delay: Duration, size: usize) -> Url {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0; 4096]).await;
            socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            tokio::time::sleep(delay).await;
            let mut body = format!("{size:x}\r\n").into_bytes();
            body.extend(std::iter::repeat_n(b'a', size));
            body.extend_from_slice(b"\r\n"); // never send EOF, so rejection cannot depend on it
            let _ = socket.write_all(&body).await;
            std::future::pending::<()>().await;
        });
        url
    }

    async fn direct() -> Client {
        Client::builder().no_proxy().build().unwrap()
    }

    #[tokio::test]
    async fn executor_401_uses_the_generation_of_the_authorization_header_sent() {
        use crate::{
            events::EventHub,
            test_support::{serve_concurrent, Reply},
            RuntimeSignals,
        };
        use std::sync::Arc;
        use tokio::sync::{mpsc, Semaphore};
        let (quota_tx, _quota_rx) = mpsc::unbounded_channel();
        let (auth_tx, mut auth_rx) = mpsc::unbounded_channel();
        let signals =
            RuntimeSignals::with_channels(Arc::new(EventHub::default()), quota_tx, auth_tx);
        let started = Arc::new(Semaphore::new(0));
        let release = Arc::new(Semaphore::new(0));
        let srv = serve_concurrent({
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            move |raw| {
                let started = Arc::clone(&started);
                let release = Arc::clone(&release);
                async move {
                    if raw
                        .to_ascii_lowercase()
                        .contains("authorization: bearer fixture-old")
                    {
                        started.add_permits(1);
                        release.acquire().await.unwrap().forget();
                    }
                    Reply::status("401 Unauthorized")
                }
            }
        })
        .await;
        let client = direct().await;
        let spec = HttpRequestSpec {
            check_401_ctx: Some("executor-fixture"),
            ..HttpRequestSpec::api_get()
        };
        let headers = |value| {
            let mut headers = HeaderMap::new();
            headers.insert(
                reqwest::header::AUTHORIZATION,
                reqwest::header::HeaderValue::from_static(value),
            );
            headers
        };
        signals.replace_oauth_session(Some("fixture-old"));
        let old_headers = headers("Bearer fixture-old");
        let old_request = signals.scope(HttpExecutor::get_with_client(
            spec,
            &client,
            &srv.base,
            &old_headers,
            |_| {},
        ));
        let (old, ()) = tokio::join!(old_request, async {
            tokio::time::timeout(Duration::from_secs(2), started.acquire())
                .await
                .expect("old auth header should arrive")
                .unwrap()
                .forget();
            signals.replace_oauth_session(Some("fixture-new"));
            release.add_permits(1);
        });
        assert_eq!(old.result.unwrap().status(), StatusCode::UNAUTHORIZED);
        assert!(auth_rx.try_recv().is_err());

        let new_headers = headers("Bearer fixture-new");
        let current = signals
            .scope(HttpExecutor::get_with_client(
                spec,
                &client,
                &srv.base,
                &new_headers,
                |_| {},
            ))
            .await;
        assert_eq!(current.result.unwrap().status(), StatusCode::UNAUTHORIZED);
        let generation = auth_rx
            .try_recv()
            .expect("current signed request must emit");
        assert!(signals.is_auth_generation(generation));
        assert_eq!(srv.hits(), 2);
    }

    #[tokio::test]
    async fn deadline_covers_streaming_after_response_headers() {
        let budget = Duration::from_millis(80);
        let client = direct().await;
        let url = chunked_server(Duration::from_secs(5), 2000).await;
        let start = Instant::now();
        let mut saw_headers = false;
        let end = send(client.get(url), budget, 65_536, |r| {
            saw_headers = r.status() == StatusCode::OK;
            BodyMode::RejectOverflow
        })
        .await;
        assert!(saw_headers, "server sent headers before the body stalled");
        assert!(end.unwrap_err().is_timeout());
        assert!(start.elapsed() >= budget && start.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn cap_rejects_chunked_body_early_and_truncates_when_requested() {
        let client = direct().await;
        for mode in [
            BodyMode::RejectOverflow,
            BodyMode::Truncate,
            BodyMode::Prefix,
        ] {
            let url = chunked_server(Duration::ZERO, 1024 * 1024).await;
            let out = send(client.get(url), Duration::from_secs(2), 65_536, |_| mode).await;
            if matches!(mode, BodyMode::RejectOverflow) {
                assert!(matches!(out, Err(HttpError::TooLarge)));
            } else {
                let response = out.unwrap();
                assert_eq!(response.body.len(), 65_536);
                assert!(response.truncated);
            }
        }
    }

    #[tokio::test]
    async fn route_refresh_reuses_original_icon_pool_and_never_sends_auth() {
        use crate::test_support::{proxied_snapshot, serve, Reply};
        use reqwest::header::{HeaderValue, AUTHORIZATION, COOKIE};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed = listener.local_addr().unwrap();
        drop(listener);
        let host = "executor32.invalid";
        let initial = Client::builder()
            .no_proxy()
            .resolve(host, closed)
            .build()
            .unwrap();
        let proxy = serve(|_| Reply::ok("icon")).await;
        let snapshot = proxied_snapshot(&proxy.base);
        let spec = HttpRequestSpec {
            pool: PoolKind::IconCdn,
            bypass_host: Some("other-mirror.invalid"),
            total_timeout: Duration::from_secs(3),
            ..HttpRequestSpec::api_get()
        };
        let mut allowed = HeaderMap::new();
        allowed.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Bearer should-not-send"),
        );
        allowed.insert(COOKIE, HeaderValue::from_static("secret=yes"));
        let snapshot = &snapshot;
        let result = HttpExecutor::run_get(
            spec,
            &initial,
            &format!("http://hidden:pw@{host}/x"),
            &allowed,
            |_| {},
            |rebuild| async move {
                assert_eq!(rebuild.pool, PoolKind::IconCdn);
                assert_eq!(rebuild.bypass_host, Some("other-mirror.invalid"));
                HttpExecutor::client_with_snapshot(rebuild, snapshot).map(Some)
            },
        )
        .await;
        assert_eq!(result.retries, 1);
        assert_eq!(result.result.unwrap().body, b"icon");
        let requests = proxy.requests();
        assert_eq!(requests.len(), 1);
        let request = requests[0].to_ascii_lowercase();
        assert!(!request.contains("authorization:") && !request.contains("cookie:"));
        assert!(!request.contains("hidden:pw"));
    }

    #[tokio::test]
    async fn buffered_text_preserves_declared_charset_and_bom_handling() {
        use crate::test_support::{serve, Reply};
        let client = direct().await;
        let srv = serve(|request| {
            if request.starts_with("GET /bom ") {
                Reply::ok(vec![0xff, 0xfe, 0x2d, 0x4e]) // UTF-16 LE BOM + 中
            } else {
                Reply::ok(vec![b'c', b'a', b'f', 0xe9])
                    .header("Content-Type", "text/plain;charset=iso-8859-1")
            }
        })
        .await;
        for (path, expected) in [("bom", "中"), ("latin", "café")] {
            let response = send(
                client.get(format!("{}/{path}", srv.base)),
                Duration::from_secs(2),
                1024,
                success_body,
            )
            .await
            .unwrap();
            assert_eq!(response.text(), expected);
        }
    }

    #[test]
    fn retry_after_supports_seconds_dates_and_overflow() {
        let now = time::macros::datetime!(2015-10-21 07:27:57 UTC);
        assert_eq!(parse_retry_after_at(Some(" 3 "), now), Some(3_000));
        assert_eq!(
            parse_retry_after_at(Some("Wed, 21 Oct 2015 07:28:00 GMT"), now),
            Some(3_000)
        );
        assert_eq!(
            parse_retry_after_at(Some("Wed, 21 Oct 2015 07:27:00 GMT"), now),
            Some(0)
        );
        assert_eq!(parse_retry_after_at(Some("bad"), now), None);
        assert_eq!(
            parse_retry_after_at(Some("99999999999999999999999999999"), now),
            Some(u64::MAX)
        );
    }
}
