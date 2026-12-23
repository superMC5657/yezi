//! GitHub GraphQL 共用的认证、限额和传输层。
use serde_json::{json, Value};
use std::time::{Duration, Instant};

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
    Other(String),
}

impl GqlError {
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
            GqlError::Other(m) => m,
        }
    }
}

/// 用原始位置生成仓库别名，坐标只经变量传入。字段集由调用方提供。
pub(super) fn repository_query<'a>(
    repos: impl Iterator<Item = (usize, &'a str, &'a str)>,
    fields: &str,
) -> (String, Value) {
    let mut defs = Vec::new();
    let mut selections = Vec::new();
    let mut vars = json!({});
    for (i, owner, repo) in repos {
        defs.push(format!("$o{i}:String!, $n{i}:String!"));
        selections.push(format!(
            "r{i}:repository(owner:$o{i},name:$n{i}) {{ ...RepoFields }}"
        ));
        vars[format!("o{i}")] = json!(owner);
        vars[format!("n{i}")] = json!(repo);
    }
    (
        format!(
            "query({}) {{ {} }} fragment RepoFields on Repository {{ {fields} }}",
            defs.join(","),
            selections.join(" ")
        ),
        vars,
    )
}

fn mentions_rate_limit(text: &str) -> bool {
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
    send_payload(
        ctx,
        &json!({ "query": query, "variables": variables }),
        op,
        timeout,
    )
    .await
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
    let auth_attempt = yezi_net::signals::AuthAttempt::for_headers(None, &headers);
    let quota = yezi_net::signals::QuotaAttempt::for_headers(None, "github.com", &headers);
    let order = quota.order();
    let request = ctx
        .client
        .post(format!("{}/graphql", ctx.api_base.trim_end_matches('/')))
        .headers(headers)
        .json(payload);
    let started = Instant::now();
    let resp = send(request, timeout, MAX_API_BYTES, |resp| {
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
    let resp = resp.map_err(|e| GqlError::Other(format!("请求 GitHub GraphQL 接口失败: {e}")))?;
    let status = resp.status().as_u16();
    if auth_attempt.check_401(status, &format!("op={op}")) {
        return Err(GqlError::Unauthorized);
    }
    quota.observe_graphql(order, status, resp.headers());
    let remaining = resp
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok()?.parse::<u32>().ok());
    if status == 429
        || (status == 403
            && (remaining == Some(0)
                || resp.headers().contains_key(reqwest::header::RETRY_AFTER)
                || mentions_rate_limit(&String::from_utf8_lossy(&resp.body))))
    {
        return Err(GqlError::RateLimited);
    }
    if status == 403 {
        return Err(GqlError::Forbidden(format!("HTTP {status}")));
    }
    if !(200..300).contains(&status) {
        return Err(GqlError::HttpStatus(status));
    }
    // Leave the final few points for explicit user actions.
    let can_page = remaining.is_none_or(|remaining| remaining > 5);
    let payload = resp
        .json()
        .map_err(|e| GqlError::Other(format!("解析 GitHub GraphQL 响应失败: {}", e)))?;
    Ok((payload, can_page))
}
