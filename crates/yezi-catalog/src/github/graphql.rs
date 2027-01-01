//! GitHub GraphQL 共用的认证、限额和传输层。
use crate::request_scope::CredentialKey;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::Instant;
use yezi_model::{FetchErrorKind, FetchFailure};

/// 已登录 GitHub GraphQL 调用上下文。
#[derive(Clone, Copy)]
pub struct GraphqlClient<'a> {
    pub client: &'a reqwest::Client,
    pub api_base: &'a str,
    pub token: &'a str,
}

/// GraphQL 调用错误分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GqlError {
    Unauthorized,
    RateLimited,
    HttpStatus(u16),
    /// `FORBIDDEN` / "Resource not accessible by integration"：顶帖回退 Reaction。
    Forbidden(String),
    /// 分类未开投票或 `UNPROCESSABLE`：顶帖回退 Reaction。
    UpvoteUnavailable(String),
    InsufficientScopes,
    /// 请求没有得到完整响应。
    Transport {
        message: String,
        timeout: bool,
    },
    Other(String),
}

pub(super) fn permission_error(error: &Value) -> Option<GqlError> {
    match error["type"].as_str()? {
        "FORBIDDEN" => Some(GqlError::Forbidden("GitHub 资源不可访问".into())),
        "INSUFFICIENT_SCOPES" => Some(GqlError::InsufficientScopes),
        _ => None,
    }
}

impl GqlError {
    /// 供界面区分提示的失败原因。
    pub(crate) fn kind(&self) -> FetchErrorKind {
        match self {
            Self::RateLimited => FetchErrorKind::RateLimited,
            Self::Transport { timeout: true, .. } => FetchErrorKind::Timeout,
            Self::Transport { .. } => FetchErrorKind::Network,
            _ => FetchErrorKind::Unavailable,
        }
    }

    pub fn into_message(self) -> String {
        match self {
            GqlError::Unauthorized => "GitHub 授权已失效 (401)，请重新登录".to_string(),
            GqlError::RateLimited => "GitHub GraphQL 请求已限流，请稍后重试".to_string(),
            GqlError::Forbidden(m) => format!("GitHub 拒绝了该操作: {}", m),
            GqlError::UpvoteUnavailable(m) => format!("当前讨论不支持投票: {}", m),
            GqlError::InsufficientScopes => {
                "当前 GitHub 授权缺少所需权限，请在设置中重新登录".to_string()
            }
            GqlError::HttpStatus(status) => {
                format!("GitHub GraphQL 接口返回 HTTP 状态码: {status}")
            }
            GqlError::Transport { message, .. } | GqlError::Other(message) => message,
        }
    }
}

impl From<GqlError> for FetchFailure {
    fn from(error: GqlError) -> Self {
        Self::new(error.kind(), error.into_message())
    }
}

/// 用原始位置生成仓库别名，坐标只经变量传入。字段集由调用方提供。
pub(super) fn repository_query<'a>(
    repos: impl Iterator<Item = (usize, &'a str, &'a str)>,
    fields: &str,
) -> (String, Value) {
    repository_query_with(repos, fields, |_, _, _| String::new())
}

/// 按批次计划为不同仓库追加各自需要的字段和变量。
pub(super) fn repository_query_with<'a>(
    repos: impl Iterator<Item = (usize, &'a str, &'a str)>,
    fields: &str,
    mut extra: impl FnMut(usize, &mut Vec<String>, &mut Value) -> String,
) -> (String, Value) {
    let mut defs = Vec::new();
    let mut selections = Vec::new();
    let mut vars = json!({});
    for (i, owner, repo) in repos {
        defs.push(format!("$o{i}:String!, $n{i}:String!"));
        let selection = extra(i, &mut defs, &mut vars);
        selections.push(format!(
            "r{i}:repository(owner:$o{i},name:$n{i}) {{ ...RepoFields {selection} }}"
        ));
        vars[format!("o{i}")] = json!(owner);
        vars[format!("n{i}")] = json!(repo);
    }
    (
        format!(
            "query({}) {{ rateLimit {{ cost }} {} }} fragment RepoFields on Repository {{ {fields} }}",
            defs.join(","),
            selections.join(" ")
        ),
        vars,
    )
}

/// 路径错误只否定相应仓库。顶层限流可能把未执行的字段置空，不能由此确认撤版。
pub(super) fn release_repository<'a>(
    body: &'a Value,
    errors: &[Value],
    index: usize,
) -> Option<&'a Value> {
    let alias = format!("r{index}");
    let repo = body["data"].get(&alias)?;
    if errors.iter().any(|e| {
        e["path"][0] == alias
            || (e["path"][0].as_str().is_none() && repo["latestRelease"].is_null())
    }) {
        return None;
    }
    Some(repo)
}

pub(super) fn mentions_rate_limit(text: &str) -> bool {
    text.to_ascii_lowercase().contains("rate limit")
}

/// HTTP 200 可以携带部分有效数据，同时通过顶层或字段错误声明限流。
pub(super) fn rate_limited(body: &Value) -> bool {
    fn limited(error: &Value) -> bool {
        error["type"]
            .as_str()
            .is_some_and(|kind| kind.starts_with("RATE_LIMIT"))
            || error["message"].as_str().is_some_and(mentions_rate_limit)
    }
    limited(body)
        || body["errors"]
            .as_array()
            .is_some_and(|errors| errors.iter().any(limited))
}

pub(super) async fn graphql_post_raw(
    ctx: GraphqlClient<'_>,
    query: &str,
    variables: Value,
    op: &str,
) -> Result<(Value, bool), GqlError> {
    post_payload(ctx, &json!({ "query": query, "variables": variables }), op).await
}

/// 单操作遇到限流立即返回。仓库批量读取则保留无错误的别名。
pub(crate) async fn post_payload(
    ctx: GraphqlClient<'_>,
    payload: &Value,
    op: &str,
) -> Result<(Value, bool), GqlError> {
    let (body, can_page) = send_payload(ctx, payload, op, super::http::api_timeout()).await?;
    if rate_limited(&body) {
        return Err(GqlError::RateLimited);
    }
    Ok((body, can_page))
}

pub(super) async fn graphql_post_raw_with_timeout(
    ctx: GraphqlClient<'_>,
    query: &str,
    variables: Value,
    op: &str,
    timeout: Duration,
) -> Result<(Value, bool), GqlError> {
    // 仅暂停同一会话的后台批量读取，不占用并发槽等待 Retry-After 到期。
    if let Some(catalog) = crate::CatalogContext::scoped() {
        let key = CredentialKey::current(Some(ctx.token));
        if catalog.graphql_retry.active(&key) {
            return Err(GqlError::RateLimited);
        }
    }
    send_payload(
        ctx,
        &json!({ "query": query, "variables": variables }),
        op,
        timeout,
    )
    .await
}

fn pause_batches(key: &CredentialKey, headers: &reqwest::header::HeaderMap, exhausted: bool) {
    if let Some(catalog) = crate::CatalogContext::scoped() {
        catalog.graphql_retry.pause(key, headers, exhausted);
    }
}

async fn send_payload(
    ctx: GraphqlClient<'_>,
    payload: &Value,
    op: &str,
    timeout: Duration,
) -> Result<(Value, bool), GqlError> {
    use yezi_net::executor::{send, success_body, BodyMode, MAX_API_BYTES};
    let headers = super::http::bearer_headers(Some(ctx.token));
    if ctx.token.trim().is_empty() || !headers.contains_key(reqwest::header::AUTHORIZATION) {
        return Err(GqlError::Unauthorized);
    }
    let key = CredentialKey::current(Some(ctx.token));
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, &headers);
    let quota = yezi_net::signals::QuotaAttempt::for_headers(None, "github.com", &headers);
    let order = quota.order();
    let request = ctx
        .client
        .post(format!("{}/graphql", ctx.api_base.trim_end_matches('/')))
        .headers(headers)
        .json(payload);
    let started = Instant::now();
    let mut limited = false;
    let mut can_page = true;
    let resp = send(request, timeout, MAX_API_BYTES, |resp| {
        // 读体超时或正文损坏时仍须遵守已收到的配额和重试时间。
        let status = resp.status().as_u16();
        let headers = resp.headers();
        quota.observe_graphql(order, status, headers);
        let remaining = headers
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok()?.parse::<u32>().ok());
        can_page = remaining.is_none_or(|n| n > 5);
        limited = remaining == Some(0)
            || status == 429
            || (status == 403 && headers.contains_key(reqwest::header::RETRY_AFTER));
        if limited && status != 401 {
            pause_batches(&key, headers, remaining == Some(0));
        }
        // 次级限流可能只在 403 正文里说明。
        if resp.status() == reqwest::StatusCode::FORBIDDEN {
            BodyMode::Truncate
        } else {
            success_body(resp)
        }
    })
    .await;
    super::metrics::http(
        super::metrics::Scene::OtherGraphql,
        resp.as_ref().ok().map(|r| r.status().as_u16()),
        started.elapsed(),
    );
    let resp = resp.map_err(|e| {
        if limited || !can_page {
            GqlError::RateLimited
        } else {
            GqlError::Transport {
                timeout: e.is_timeout(),
                message: format!("请求 GitHub GraphQL 接口失败: {e}"),
            }
        }
    })?;
    let status = resp.status().as_u16();
    if auth_attempt.check_401(status, &format!("op={op}")) {
        return Err(GqlError::Unauthorized);
    }
    if limited && !(200..300).contains(&status) {
        return Err(GqlError::RateLimited);
    }
    if status == 403 && mentions_rate_limit(&String::from_utf8_lossy(&resp.body)) {
        pause_batches(&key, resp.headers(), false);
        return Err(GqlError::RateLimited);
    }
    if status == 403 {
        return Err(GqlError::Forbidden(format!("HTTP {status}")));
    }
    if !(200..300).contains(&status) {
        return Err(GqlError::HttpStatus(status));
    }
    let bytes = resp.body.len();
    let payload: Value = resp.json().map_err(|e| {
        if !can_page {
            GqlError::RateLimited
        } else {
            GqlError::Other(format!("解析 GitHub GraphQL 响应失败: {e}"))
        }
    })?;
    if !limited && rate_limited(&payload) {
        pause_batches(&key, resp.headers(), false);
    }
    super::metrics::graphql(bytes, payload["data"]["rateLimit"]["cost"].as_u64());
    Ok((payload, can_page))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{serve_concurrent, Reply};

    #[tokio::test]
    async fn slow_and_unreachable_servers_are_told_apart() {
        let slow = serve_concurrent(|_| async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Reply::ok("{}")
        })
        .await;
        let client = reqwest::Client::new();
        let cases = [
            (slow.base.as_str(), FetchErrorKind::Timeout),
            ("http://127.0.0.1:1", FetchErrorKind::Network),
        ];
        for (api_base, kind) in cases {
            let ctx = GraphqlClient {
                client: &client,
                api_base,
                token: "synthetic",
            };
            let budget = if kind == FetchErrorKind::Timeout {
                50
            } else {
                5_000
            };
            let reply = graphql_post_raw_with_timeout(
                ctx,
                "{}",
                json!({}),
                "test",
                Duration::from_millis(budget),
            );
            assert_eq!(FetchFailure::from(reply.await.unwrap_err()).kind, kind);
        }
    }
}
