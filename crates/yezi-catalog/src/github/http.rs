//! GitHub 内本地 HTTP/日志/兜底 helpers（github + commands 共用）。

use crate::models::{AppCore, AppSummary};
use crate::request_scope::CredentialKey;
use reqwest::header::{HeaderMap, HeaderValue, IF_NONE_MATCH};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

#[derive(Debug, Clone)]
pub(crate) enum EtagGetOutcome {
    Fresh { text: String, etag: Option<String> },
    NotModified,
    Unauthorized,
    Failed,
}

/// 通用 ETag GET 请求通道：挂载 `If-None-Match`，处理 304 / 401 / 200 结果并上报限流；
/// 不直接打日志，交由上层宽事件统一汇总。
pub(crate) async fn get_with_etag(
    client: &reqwest::Client,
    canonical_url: &str,
    api_base: Option<&str>,
    base_headers: &HeaderMap,
    cached_etag: Option<&str>,
) -> EtagGetOutcome {
    get_with_etag_diag(client, canonical_url, api_base, base_headers, cached_etag)
        .await
        .0
}

/// 分页感知的 ETag GET 通道：除 `EtagGetOutcome` 外同时解析响应头 `Link` 中的 `rel="next"`。
pub(crate) async fn get_with_etag_with_link(
    client: &reqwest::Client,
    canonical_url: &str,
    api_base: Option<&str>,
    base_headers: &HeaderMap,
    cached_etag: Option<&str>,
) -> (EtagGetOutcome, bool) {
    let (outcome, _diag, has_next) = get_with_etag_diag_inner(
        client,
        canonical_url,
        api_base,
        base_headers,
        cached_etag,
        None,
    )
    .await;
    (outcome, has_next)
}

/// 分页感知 + 诊断摘要的 ETag GET 通道：返回 `(EtagGetOutcome, HttpDiag, has_next)`，
/// 供需要按 HTTP 状态区分错误文案的分页调用方使用。
pub(crate) async fn get_with_etag_with_link_diag(
    client: &reqwest::Client,
    canonical_url: &str,
    api_base: Option<&str>,
    base_headers: &HeaderMap,
    cached_etag: Option<&str>,
) -> (EtagGetOutcome, crate::log_support::HttpDiag, bool) {
    get_with_etag_diag_inner(
        client,
        canonical_url,
        api_base,
        base_headers,
        cached_etag,
        None,
    )
    .await
}

/// 带诊断摘要的 ETag GET 通道（返回 `(EtagGetOutcome, HttpDiag)` 供宽事件聚合作业使用）。
pub(crate) async fn get_with_etag_diag(
    client: &reqwest::Client,
    canonical_url: &str,
    api_base: Option<&str>,
    base_headers: &HeaderMap,
    cached_etag: Option<&str>,
) -> (EtagGetOutcome, crate::log_support::HttpDiag) {
    let (outcome, diag, _) = get_with_etag_diag_inner(
        client,
        canonical_url,
        api_base,
        base_headers,
        cached_etag,
        None,
    )
    .await;
    (outcome, diag)
}

/// 每个配额资源独立冷却，只接受当前凭据会话的响应。
#[derive(Default)]
pub(crate) struct BatchCooldown(Mutex<Option<(CredentialKey, Instant)>>);

impl BatchCooldown {
    pub(super) fn active(&self, key: &CredentialKey) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|(owner, until)| owner == key && Instant::now() < *until)
    }

    pub(super) fn pause(&self, key: &CredentialKey, headers: &HeaderMap, exhausted: bool) {
        let retry_after = yezi_net::executor::parse_retry_after_ms(
            headers
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|h| h.to_str().ok()),
        )
        .map(Duration::from_millis);
        let reset = headers
            .get("x-ratelimit-reset")
            .filter(|_| exhausted)
            .and_then(|h| h.to_str().ok()?.parse::<i64>().ok())
            .map(
                |epoch| Duration::from_secs(epoch.saturating_sub(crate::now_secs()).max(0) as u64),
            );
        // 主配额和次级限流可能同时生效，缺少时间提示时至少等待一分钟。
        let delay = retry_after.max(reset).unwrap_or(Duration::from_secs(60));
        let Some(until) = Instant::now().checked_add(delay) else {
            return;
        };
        let mut retry = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if key.is_current()
            && !retry
                .as_ref()
                .is_some_and(|(owner, old)| owner == key && *old >= until)
        {
            *retry = Some((key.clone(), until));
        }
    }
}

/// 鉴权失败停止本批。REST 主配额冷却由平台和趋势的逐仓请求共享。
pub(crate) struct BatchStop {
    stopped: std::sync::atomic::AtomicBool,
    key: CredentialKey,
    cooldown: Arc<BatchCooldown>,
}

impl BatchStop {
    pub(crate) fn new(ctx: &crate::CatalogContext, key: CredentialKey) -> Self {
        Self {
            stopped: Default::default(),
            key,
            cooldown: ctx.rest_core_retry.clone(),
        }
    }

    pub(super) fn stop(&self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(std::sync::atomic::Ordering::Relaxed) || self.cooldown.active(&self.key)
    }

    fn observe(&self, status: u16, headers: &HeaderMap) {
        let exhausted = headers
            .get("x-ratelimit-remaining")
            .is_some_and(|v| v == "0");
        if status == 401 {
            self.stop();
        } else if exhausted || quota_refused(status, headers) {
            self.stop();
            self.cooldown.pause(&self.key, headers, exhausted);
        }
    }
}

pub(crate) async fn get_with_etag_diag_inner(
    client: &reqwest::Client,
    canonical_url: &str,
    api_base: Option<&str>,
    base_headers: &HeaderMap,
    cached_etag: Option<&str>,
    batch: Option<&BatchStop>,
) -> (EtagGetOutcome, crate::log_support::HttpDiag, bool) {
    let url = crate::github::CatalogService::request_url(canonical_url, api_base);
    let mut headers = base_headers.clone();
    if let Some(etag) = cached_etag {
        if !etag.trim().is_empty() {
            if let Ok(val) = HeaderValue::from_str(etag) {
                headers.insert(IF_NONE_MATCH, val);
            }
        }
    }
    let start = std::time::Instant::now();
    let mut rate_summary: Option<String> = None;
    let mut seen_status = None;
    let mut rate_limited = false;
    use yezi_net::executor::{HttpError, HttpExecutor, HttpRequestSpec};
    let mut spec = HttpRequestSpec {
        observe_host_quota: Some("github.com"),
        // 403 既可能是限流也可能是拒绝访问，正文用来区分。
        forbidden_body_bytes: 4096,
        ..HttpRequestSpec::api_get()
    };
    if batch.is_some() {
        spec.retry_policy = yezi_net::executor::D7Policy::Never;
    }
    let got = HttpExecutor::get_with_client(spec, client, &url, &headers, |r| {
        seen_status = Some(r.status().as_u16());
        rate_limited = quota_refused(r.status().as_u16(), r.headers());
        if let Some(stop) = batch {
            stop.observe(r.status().as_u16(), r.headers());
        }
        if let Some(rs) = crate::log_support::rate_limit_summary(r.headers()) {
            rate_summary = Some(rs);
        }
    })
    .await;
    super::metrics::http(
        super::metrics::Scene::OtherRest,
        got.result.as_ref().ok().map(|r| r.status().as_u16()),
        start.elapsed(),
    );
    let res = match got.result {
        Ok(r) => r,
        Err(e) => {
            let diag = crate::log_support::HttpDiag {
                status: seen_status,
                elapsed_ms: start.elapsed().as_millis(),
                retries: got.retries,
                bytes: 0,
                err_reason: Some(match e {
                    e if e.is_timeout() => HttpError::Timeout.to_string(),
                    HttpError::Transport(e) => crate::log_support::http_err_reason(&e),
                    e => crate::log_support::short_reason(&e.to_string()),
                }),
                rate_summary,
                rate_limited,
            };
            return (EtagGetOutcome::Failed, diag, false);
        }
    };
    let status = res.status();
    if status == reqwest::StatusCode::FORBIDDEN
        && super::graphql::mentions_rate_limit(&String::from_utf8_lossy(&res.body))
    {
        rate_limited = true;
        if let Some(stop) = batch {
            stop.stop();
            stop.cooldown.pause(&stop.key, res.headers(), false);
        }
    }
    let has_next = crate::github::developer_starred::link_has_next(
        res.headers()
            .get(reqwest::header::LINK)
            .and_then(|h| h.to_str().ok()),
    );
    let mut diag = crate::log_support::HttpDiag {
        status: Some(status.as_u16()),
        elapsed_ms: start.elapsed().as_millis(),
        retries: got.retries,
        bytes: 0,
        err_reason: None,
        rate_summary,
        rate_limited,
    };
    if status == reqwest::StatusCode::NOT_MODIFIED {
        return (EtagGetOutcome::NotModified, diag, has_next);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED {
        diag.err_reason = Some("http_401".to_string());
        return (EtagGetOutcome::Unauthorized, diag, false);
    }
    if !status.is_success() {
        diag.err_reason = Some(format!("http_{}", status.as_u16()));
        return (EtagGetOutcome::Failed, diag, false);
    }
    let etag = res
        .headers()
        .get("etag")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string());
    let text = res.text();
    diag.bytes = text.len();
    diag.elapsed_ms = start.elapsed().as_millis();
    (EtagGetOutcome::Fresh { text, etag }, diag, has_next)
}

/// 响应头表明请求因配额被拒。
pub(crate) fn quota_refused(status: u16, headers: &HeaderMap) -> bool {
    let exhausted = headers
        .get("x-ratelimit-remaining")
        .is_some_and(|v| v == "0");
    status == 429
        || (status == 403 && (exhausted || headers.contains_key(reqwest::header::RETRY_AFTER)))
}

/// 供界面区分提示的失败原因。403 只在确认是配额时算限流。
pub(crate) fn failure_kind(diag: &crate::log_support::HttpDiag) -> yezi_model::FetchErrorKind {
    use yezi_model::FetchErrorKind::*;
    let timed_out = |reason: &String| *reason == yezi_net::executor::HttpError::Timeout.to_string();
    match diag.status {
        _ if diag.rate_limited => RateLimited,
        _ if diag.err_reason.as_ref().is_some_and(timed_out) => Timeout,
        Some(_) => Unavailable,
        None => Network,
    }
}

/// UA 常量统一在 `forge::http` SSOT；ACCEPT 由 `ApiPreset::GithubApi` 表驱动。
pub(crate) const GH_USER_AGENT: &str = crate::forge::http::USER_AGENT_VALUE;

/// github 内统一秒级时间戳（与 `db::now_secs` 同语义）。
pub(crate) fn now_secs() -> i64 {
    crate::now_secs()
}

/// 统一 API 超时（读取项目配置）。
pub(crate) fn api_timeout() -> std::time::Duration {
    std::time::Duration::from_secs(
        crate::config::get_project_config()
            .network
            .api_timeout_seconds,
    )
}

/// 统一 API 客户端构造（委托 `forge::http` SSOT）。
pub(crate) fn build_api_client() -> Result<reqwest::Client, String> {
    crate::forge::http::new_api_client()
}

/// `token {}` 方案（含 ACCEPT）。
/// 薄包装：函数体委托 `forge::http` 表驱动预设（`Token` 小写前缀不可合错）。
pub(crate) fn token_headers(token: Option<&str>) -> HeaderMap {
    crate::forge::http::preset_headers(
        crate::forge::http::ApiPreset::GithubApi,
        token,
        crate::forge::http::AuthScheme::Token,
    )
}

/// `Bearer {}` 方案（含 ACCEPT）。
/// 薄包装：函数体委托 `forge::http` 表驱动预设。
pub(crate) fn bearer_headers(token: Option<&str>) -> HeaderMap {
    crate::forge::http::preset_headers(
        crate::forge::http::ApiPreset::GithubApi,
        token,
        crate::forge::http::AuthScheme::Bearer,
    )
}

/// 分类元信息结构体。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CategoryMeta {
    pub key: &'static str,
    pub name: &'static str,
    pub gradient: &'static str,
}

pub use yezi_model::github_meta::DEFAULT_ICON_BG;

/// 与 `yezi-catalog` 仓库 `guessCategory` 同源的分类关键词表（system/network/media/security/dev/graphics/office/reading/ops/games）。
/// 依据 description（含中文与英文）及 GitHub topics 标签推断最贴切的分类。
pub fn guess_category(
    desc: Option<&str>,
    desc_en: Option<&str>,
    topics: &[String],
) -> CategoryMeta {
    let mut text = String::new();
    if let Some(d) = desc {
        text.push_str(d);
        text.push(' ');
    }
    if let Some(d) = desc_en {
        text.push_str(d);
        text.push(' ');
    }
    for topic in topics {
        text.push_str(topic);
        text.push(' ');
    }
    let text = text.to_lowercase();

    if text.contains("remote")
        || text.contains("desktop")
        || text.contains("cleaner")
        || text.contains("launcher")
        || text.contains("file manager")
    {
        return CategoryMeta {
            key: "system",
            name: "系统实用",
            gradient: DEFAULT_ICON_BG,
        };
    }
    if text.contains("network")
        || text.contains("transfer")
        || text.contains("download")
        || text.contains("torrent")
        || text.contains("proxy")
        || text.contains("vpn")
    {
        return CategoryMeta {
            key: "network",
            name: "网络工具",
            gradient: "linear-gradient(135deg, #0284c7, #0369a1)",
        };
    }
    if text.contains("player")
        || text.contains("video")
        || text.contains("audio")
        || text.contains("music")
        || text.contains("stream")
        || text.contains("record")
    {
        return CategoryMeta {
            key: "media",
            name: "影音视听",
            gradient: "linear-gradient(135deg, #ec4899, #be185d)",
        };
    }
    if text.contains("password")
        || text.contains("security")
        || text.contains("crypto")
        || text.contains("2fa")
        || text.contains("otp")
        || text.contains("authenticator")
    {
        return CategoryMeta {
            key: "security",
            name: "安全隐私",
            gradient: "linear-gradient(135deg, #059669, #047857)",
        };
    }
    if text.contains("editor")
        || text.contains("terminal")
        || text.contains("git")
        || text.contains("code")
        || text.contains("developer")
        || text.contains("api")
    {
        return CategoryMeta {
            key: "dev",
            name: "开发工具",
            gradient: "linear-gradient(135deg, #2563eb, #1d4ed8)",
        };
    }
    if text.contains("image")
        || text.contains("paint")
        || text.contains("photo")
        || text.contains("screenshot")
        || text.contains("3d")
        || text.contains("svg")
    {
        return CategoryMeta {
            key: "graphics",
            name: "图形设计",
            gradient: "linear-gradient(135deg, #8b5cf6, #6d28d9)",
        };
    }
    if text.contains("note")
        || text.contains("markdown")
        || text.contains("pdf")
        || text.contains("office")
        || text.contains("todo")
        || text.contains("calendar")
    {
        return CategoryMeta {
            key: "office",
            name: "效率办公",
            gradient: "linear-gradient(135deg, #d97706, #b45309)",
        };
    }
    if text.contains("book")
        || text.contains("reader")
        || text.contains("rss")
        || text.contains("epub")
        || text.contains("feed")
    {
        return CategoryMeta {
            key: "reading",
            name: "学习阅读",
            gradient: "linear-gradient(135deg, #0d9488, #0f766e)",
        };
    }
    if text.contains("docker")
        || text.contains("kubernetes")
        || text.contains("monitor")
        || text.contains("database")
        || text.contains("server")
    {
        return CategoryMeta {
            key: "ops",
            name: "极客运维",
            gradient: "linear-gradient(135deg, #4f46e5, #3730a3)",
        };
    }
    if text.contains("game") || text.contains("emulator") || text.contains("arcade") {
        return CategoryMeta {
            key: "games",
            name: "休闲游戏",
            gradient: "linear-gradient(135deg, #e11d48, #be123c)",
        };
    }

    CategoryMeta {
        key: "dev",
        name: "开发工具",
        gradient: "linear-gradient(135deg, #2563eb, #1d4ed8)",
    }
}

/// 构造未收录仓库的兜底 `AppSummary`；`probe` 为 false 时置空图标由后台异步补探。
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fallback_summary(
    client: &reqwest::Client,
    id: String,
    name: String,
    owner: String,
    repo: String,
    description: String,
    description_en: Option<String>,
    stars: u64,
    forks: u64,
    license: String,
    topics: &[String],
    homepage: Option<String>,
    probe: bool,
    confirmed_icon: Option<String>,
    token: Option<&str>,
) -> AppSummary {
    let cat = guess_category(Some(&description), description_en.as_deref(), topics);
    let confirmed = confirmed_icon;
    let icon = if let Some(ci) = confirmed {
        ci
    } else if probe {
        // 同步适配器唯一口：`probe_single_live`（L2→L3，仅默认分支，与流式核同源）。
        // 无 token 只探 L2（保护匿名配额），有 token 才含 Trees，不另起内联探。
        let hdrs_opt = token
            .filter(|t| !t.trim().is_empty())
            .map(|tok| token_headers(Some(tok)));
        let icon_client = crate::forge::http::icon_client();
        crate::icons::probe_single_live(&icon_client, client, hdrs_opt.as_ref(), &owner, &repo)
            .await
            .ok()
            .flatten()
            .map(|(url, _level)| url)
            .unwrap_or_default()
    } else {
        String::new()
    };

    AppSummary {
        core: AppCore {
            id,
            name,
            description_en,
            owner,
            repo,
            icon,
            icon_bg: cat.gradient.to_string(),
            description,
            stars,
            forks,
            license,
            latest_version: "latest".to_string(),
            category: cat.key.to_string(),
            category_name: cat.name.to_string(),
            is_verified: false,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage,
            platforms: Vec::new(),
            is_cataloged: None,
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_guess_category_all_10_kinds() {
        assert_eq!(
            guess_category(Some("A remote desktop client"), None, &[]).key,
            "system"
        );
        assert_eq!(
            guess_category(Some("High performance proxy and vpn"), None, &[]).key,
            "network"
        );
        assert_eq!(
            guess_category(Some("Music and video stream player"), None, &[]).key,
            "media"
        );
        assert_eq!(
            guess_category(Some("Password manager and 2fa authenticator"), None, &[]).key,
            "security"
        );
        assert_eq!(
            guess_category(Some("Code editor and terminal"), None, &[]).key,
            "dev"
        );
        assert_eq!(
            guess_category(Some("3D image paint and photo screenshot"), None, &[]).key,
            "graphics"
        );
        assert_eq!(
            guess_category(Some("Markdown note and pdf office tool"), None, &[]).key,
            "office"
        );
        assert_eq!(
            guess_category(Some("RSS feed reader and book library"), None, &[]).key,
            "reading"
        );
        assert_eq!(
            guess_category(Some("Docker container and kubernetes server"), None, &[]).key,
            "ops"
        );
        assert_eq!(
            guess_category(Some("Retro arcade game emulator"), None, &[]).key,
            "games"
        );
    }

    #[test]
    fn test_guess_category_fallback_to_dev() {
        assert_eq!(
            guess_category(Some("Unmatched generic project"), None, &[]).key,
            "dev"
        );
        assert_eq!(guess_category(None, None, &[]).key, "dev");
    }

    #[test]
    fn test_guess_category_via_topics() {
        assert_eq!(
            guess_category(None, None, &["proxy".to_string(), "vpn".to_string()]).key,
            "network"
        );
        assert_eq!(
            guess_category(None, None, &["emulator".to_string()]).key,
            "games"
        );
    }

    #[tokio::test]
    async fn test_fallback_summary_confirmed_icon_semantics() {
        let client = reqwest::Client::new();

        // 当 confirmed_icon 为 None 且 probe 为 false 时，icon 必须置空
        let summary_none = fallback_summary(
            &client,
            "demo/app".to_string(),
            "app".to_string(),
            "demo".to_string(),
            "app".to_string(),
            "Demo description".to_string(),
            None,
            10,
            2,
            "MIT".to_string(),
            &[],
            None,
            false,
            None,
            None,
        )
        .await;
        assert_eq!(summary_none.core.icon, "");
        // 未知仓库返回 []，由前端 virtual-Other 接管。
        assert!(summary_none.core.platforms.is_empty());

        // 当 confirmed_icon 存在时，无论是 probe=true 还是 probe=false 均优先使用 confirmed_icon
        let custom_uri = "data:image/png;base64,testdata";
        let summary_confirmed = fallback_summary(
            &client,
            "demo/app".to_string(),
            "app".to_string(),
            "demo".to_string(),
            "app".to_string(),
            "Demo description".to_string(),
            None,
            10,
            2,
            "MIT".to_string(),
            &[],
            None,
            false,
            Some(custom_uri.to_string()),
            None,
        )
        .await;
        assert_eq!(summary_confirmed.core.icon, custom_uri);
        // platforms 未知仓库一律 []。
        assert!(summary_confirmed.core.platforms.is_empty());
    }

    #[tokio::test]
    async fn test_fallback_summary_platforms_empty_no_windows_stamp() {
        let client = reqwest::Client::new();
        let summary = fallback_summary(
            &client,
            "unknown/repo".to_string(),
            "repo".to_string(),
            "unknown".to_string(),
            "repo".to_string(),
            "Unknown repo".to_string(),
            None,
            0,
            0,
            "MIT".to_string(),
            &[],
            None,
            false,
            None,
            None,
        )
        .await;
        assert!(summary.core.platforms.is_empty());
        assert!(!summary.core.platforms.contains(&"windows".to_string()));
        assert!(!summary.core.platforms.contains(&"other".to_string()));
    }
}
