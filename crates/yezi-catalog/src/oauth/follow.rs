use super::GITHUB_API_BASE;

/// 构造 GitHub Follow 调度目标，避免在调用方重复判断个人/组织分支。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowTarget {
    User,
    Org,
}

impl FollowTarget {
    pub fn from_is_org(is_org: bool) -> Self {
        if is_org {
            Self::Org
        } else {
            Self::User
        }
    }

    pub async fn check(&self, token: &str, login: &str) -> Result<bool, String> {
        match self {
            Self::User => check_following_with_base(token, login, None).await,
            Self::Org => check_org_following_with_base(token, login, None).await,
        }
    }

    pub async fn set_following(
        &self,
        token: &str,
        login: &str,
        follow: bool,
    ) -> Result<(), String> {
        match (self, follow) {
            (Self::User, true) => follow_user_with_base(token, login, None).await,
            (Self::User, false) => unfollow_user_with_base(token, login, None).await,
            (Self::Org, _) => mutate_org_follow_with_base(token, login, follow, None).await,
        }
    }
}

fn resolve_api_base(api_base: Option<&str>) -> &str {
    api_base
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(|b| b.trim_end_matches('/'))
        .unwrap_or(GITHUB_API_BASE)
}

fn following_api_url_with_base(username: &str, api_base: Option<&str>) -> Result<String, String> {
    let clean = crate::github::validate_github_username(username)?;
    let base = resolve_api_base(api_base);
    Ok(format!(
        "{}/user/following/{}",
        base,
        urlencoding::encode(clean)
    ))
}

async fn check_following_with_base(
    token: &str,
    username: &str,
    api_base: Option<&str>,
) -> Result<bool, String> {
    let url = following_api_url_with_base(username, api_base)?;
    let resp = super::authed_req(reqwest::Method::GET, &url, token, "查询关注状态失败").await?;
    match resp.status().as_u16() {
        204 => Ok(true),
        404 => Ok(false),
        code => {
            let op_ctx = format!("op=check_following user={}", username.trim());
            super::map_auth_status(
                code,
                &op_ctx,
                "GitHub 授权已失效 (401)，请重新登录",
                "GitHub API 限额已耗尽 (403)，请稍后重试",
            )?;
            Err(format!("查询关注状态失败，HTTP 状态码: {}", code))
        }
    }
}

async fn follow_user_with_base(
    token: &str,
    username: &str,
    api_base: Option<&str>,
) -> Result<(), String> {
    mutate_follow_with_base(
        reqwest::Method::PUT,
        token,
        username,
        api_base,
        "关注失败",
        "op=follow_user",
        "关注失败 (403)：令牌缺少 user:follow 权限或 API 限额已耗尽",
    )
    .await
}

async fn unfollow_user_with_base(
    token: &str,
    username: &str,
    api_base: Option<&str>,
) -> Result<(), String> {
    mutate_follow_with_base(
        reqwest::Method::DELETE,
        token,
        username,
        api_base,
        "取消关注失败",
        "op=unfollow_user",
        "取消关注失败 (403)：令牌缺少 user:follow 权限或 API 限额已耗尽",
    )
    .await
}

async fn mutate_follow_with_base(
    method: reqwest::Method,
    token: &str,
    username: &str,
    api_base: Option<&str>,
    action_label: &str,
    op_tag: &str,
    forbidden_msg: &str,
) -> Result<(), String> {
    let url = following_api_url_with_base(username, api_base)?;
    let resp = super::authed_req(method, &url, token, action_label).await?;
    if resp.status().is_success() {
        return Ok(());
    }
    let code = resp.status().as_u16();
    let op_ctx = format!("{} user={}", op_tag, username.trim());
    super::map_auth_status(
        code,
        &op_ctx,
        "GitHub 授权已失效 (401)，请重新登录",
        forbidden_msg,
    )?;
    Err(format!("{}，HTTP 状态码: {}", action_label, resp.status()))
}

/// 从 GitHub GraphQL `INSUFFICIENT_SCOPES` 错误文本中提取缺失 scope，避免误报成固定 scope。
fn format_insufficient_scope_error(action_label: &str, raw_msg: &str) -> String {
    const MARKER: &str = "requires one of the following scopes: [";
    if let Some(start) = raw_msg.find(MARKER) {
        let rest = &raw_msg[start + MARKER.len()..];
        if let Some(end) = rest.find(']') {
            let scopes: Vec<&str> = rest[..end]
                .split(',')
                .map(|s| s.trim().trim_matches(|c| c == '\'' || c == '"'))
                .filter(|s| !s.is_empty())
                .collect();
            if !scopes.is_empty() {
                return format!(
                    "{}：当前登录凭据缺少 {} 权限，请在「设置」中重新登录",
                    action_label,
                    scopes.join(", ")
                );
            }
        }
    }
    format!(
        "{}：当前登录凭据权限不足，请在「设置」中重新登录（{}）",
        action_label,
        raw_msg.trim()
    )
}

async fn post_follow_graphql(
    token: &str,
    api_base: Option<&str>,
    payload: serde_json::Value,
    action_label: &str,
    op_tag: &str,
    org: &str,
) -> Result<serde_json::Value, String> {
    use crate::github::graphql::{post_payload, GqlError, GraphqlClient};
    let ctx = GraphqlClient {
        client: &crate::shared_http_client(),
        api_base: resolve_api_base(api_base),
        token,
    };
    let (val, _) = match post_payload(ctx, &payload, op_tag).await {
        Ok(response) => response,
        Err(GqlError::Forbidden(_)) => {
            let mut ev = crate::z_log::WideEvent::new("oauth", "forbidden");
            ev.field("status", 403)
                .dev("ctx", format!("{op_tag} org={org}"));
            ev.warn();
            return Err(format!(
                "{action_label} (403)：令牌缺少 read:org 或 user 权限，或 API 限额已耗尽"
            ));
        }
        Err(err) => return Err(err.into_message()),
    };
    if let Some(errs) = val.get("errors").and_then(|e| e.as_array()) {
        if let Some(first) = errs.first() {
            let err_type = first.get("type").and_then(|t| t.as_str()).unwrap_or("");
            let raw_msg = first
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("GraphQL error");
            if err_type == "INSUFFICIENT_SCOPES" {
                return Err(format_insufficient_scope_error(action_label, raw_msg));
            }
            return Err(format!("{}失败: {}", action_label, raw_msg));
        }
    }
    Ok(val)
}

async fn check_org_following_with_base(
    token: &str,
    org: &str,
    api_base: Option<&str>,
) -> Result<bool, String> {
    let clean = crate::github::validate_github_username(org)?;
    let val = post_follow_graphql(
        token,
        api_base,
        serde_json::json!({
            "query": "query($login: String!) { organization(login: $login) { id viewerIsFollowing } }",
            "variables": { "login": clean }
        }),
        "查询组织关注状态",
        "check_org_following",
        clean,
    )
    .await?;
    Ok(val
        .pointer("/data/organization/viewerIsFollowing")
        .and_then(|v| v.as_bool())
        .unwrap_or(false))
}

async fn mutate_org_follow_with_base(
    token: &str,
    org: &str,
    follow: bool,
    api_base: Option<&str>,
) -> Result<(), String> {
    let clean = crate::github::validate_github_username(org)?;
    let action_label = if follow {
        "关注组织"
    } else {
        "取消关注组织"
    };
    let op_tag = if follow { "follow_org" } else { "unfollow_org" };

    let lookup = post_follow_graphql(
        token,
        api_base,
        serde_json::json!({
            "query": "query($login: String!) { organization(login: $login) { id } }",
            "variables": { "login": clean }
        }),
        action_label,
        op_tag,
        clean,
    )
    .await?;

    let org_id = lookup
        .pointer("/data/organization/id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("未找到 GitHub 组织: {}", clean))?;

    let mutation = if follow {
        "mutation($id: ID!) { followOrganization(input: { organizationId: $id }) { organization { viewerIsFollowing } } }"
    } else {
        "mutation($id: ID!) { unfollowOrganization(input: { organizationId: $id }) { organization { viewerIsFollowing } } }"
    };
    post_follow_graphql(
        token,
        api_base,
        serde_json::json!({
            "query": mutation,
            "variables": { "id": org_id }
        }),
        action_label,
        op_tag,
        clean,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod follow_tests {
    use super::*;
    use crate::github::developer_starred::test_support::*;
    use std::collections::HashMap;

    #[tokio::test]
    async fn test_check_following_maps_204_404_and_auth_errors() {
        let mut routes = HashMap::new();
        routes.insert(
            "/user/following/alice".to_string(),
            MockResp {
                status: 204,
                reason: "No Content",
                etag: None,
                body: String::new(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/user/following/bob".to_string(),
            MockResp {
                status: 404,
                reason: "Not Found",
                etag: None,
                body: String::new(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/user/following/carol".to_string(),
            MockResp {
                status: 403,
                reason: "Forbidden",
                etag: None,
                body: String::new(),
                honor_inm: None,
            },
        );

        let srv = spawn_mock(routes).await;
        assert!(check_following_with_base("tok", "alice", Some(&srv.base))
            .await
            .unwrap());
        assert!(!check_following_with_base("tok", "bob", Some(&srv.base))
            .await
            .unwrap());
        let err = check_following_with_base("tok", "carol", Some(&srv.base))
            .await
            .expect_err("403 must return error");
        assert!(err.contains("403"));
    }

    #[tokio::test]
    async fn test_follow_and_unfollow_user_handle_success_and_forbidden() {
        let mut routes = HashMap::new();
        routes.insert(
            "/user/following/alice".to_string(),
            MockResp {
                status: 204,
                reason: "No Content",
                etag: None,
                body: String::new(),
                honor_inm: None,
            },
        );
        routes.insert(
            "/user/following/locked".to_string(),
            MockResp {
                status: 403,
                reason: "Forbidden",
                etag: None,
                body: String::new(),
                honor_inm: None,
            },
        );

        let srv = spawn_mock(routes).await;
        follow_user_with_base("tok", "alice", Some(&srv.base))
            .await
            .unwrap();
        unfollow_user_with_base("tok", "alice", Some(&srv.base))
            .await
            .unwrap();
        let err = follow_user_with_base("tok", "locked", Some(&srv.base))
            .await
            .expect_err("403 follow must return error");
        assert!(err.contains("403"));
    }

    #[tokio::test]
    async fn test_follow_rejects_invalid_usernames_without_network() {
        let srv = spawn_mock(HashMap::new()).await;
        for bad in ["", "   ", "../evil", "foo/bar", "-bad"] {
            assert!(check_following_with_base("tok", bad, Some(&srv.base))
                .await
                .is_err());
            assert!(follow_user_with_base("tok", bad, Some(&srv.base))
                .await
                .is_err());
            assert!(unfollow_user_with_base("tok", bad, Some(&srv.base))
                .await
                .is_err());
        }
        assert!(srv.request_counts.lock().unwrap().is_empty());
    }

    async fn spawn_org_graphql_mock<F>(
        handler: F,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
    )
    where
        F: Fn(&serde_json::Value) -> (u16, serde_json::Value) + Send + Sync + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen_clone = seen.clone();
        let handler = std::sync::Arc::new(handler);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut raw = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len: usize = 0;
                loop {
                    let n = match sock.read(&mut tmp).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    raw.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let head = String::from_utf8_lossy(&raw[..pos]);
                            for line in head.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(he) = header_end {
                        if raw.len() >= he + content_len {
                            break;
                        }
                    }
                }
                let body_bytes = header_end.map(|he| &raw[he..]).unwrap_or(&[]);
                let req_json: serde_json::Value =
                    serde_json::from_slice(body_bytes).unwrap_or(serde_json::Value::Null);
                seen_clone.lock().unwrap().push(req_json.clone());
                let (status, resp_json) = handler(&req_json);
                let body = resp_json.to_string();
                let resp = format!(
                    "HTTP/1.1 {} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    status,
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        (format!("http://{}", addr), seen)
    }

    #[tokio::test]
    async fn org_graphql_keeps_rest_quota_and_stops_mutation_on_rate_limit() {
        use crate::test_support::{serve_concurrent, Reply};
        let (quota_tx, mut quota_rx) = tokio::sync::mpsc::unbounded_channel();
        let (auth_tx, _auth_rx) = tokio::sync::mpsc::unbounded_channel();
        let signals = crate::RuntimeSignals::with_channels(
            std::sync::Arc::new(crate::events::EventHub::default()),
            quota_tx,
            auth_tx,
        );
        signals.replace_oauth_session(Some("tok"));
        let srv = serve_concurrent(|_| async {
            Reply::ok(r#"{"message":"secondary rate limit","data":{"organization":{"id":"org"}}}"#)
                .header("X-RateLimit-Limit", "5000")
                .header("X-RateLimit-Remaining", "42")
                .header("X-RateLimit-Reset", "1999999999")
        })
        .await;
        let err = signals
            .scope(mutate_org_follow_with_base(
                "tok",
                "acme",
                true,
                Some(&srv.base),
            ))
            .await
            .unwrap_err();
        assert!(err.contains("限流"));
        assert!(quota_rx.try_recv().is_err());
        assert_eq!(srv.hits(), 1);
    }

    #[tokio::test]
    async fn test_org_follow_check_and_mutations_via_graphql() {
        let (base, seen) = spawn_org_graphql_mock(|req| {
            let query = req.get("query").and_then(|q| q.as_str()).unwrap_or("");
            if query.contains("viewerIsFollowing") && query.contains("organization(login") {
                let login = req
                    .pointer("/variables/login")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                (
                    200,
                    serde_json::json!({
                        "data": {
                            "organization": {
                                "id": "ORG_NODE_1",
                                "viewerIsFollowing": login == "stablyai"
                            }
                        }
                    }),
                )
            } else if query.contains("organization(login") {
                (
                    200,
                    serde_json::json!({
                        "data": { "organization": { "id": "ORG_NODE_1" } }
                    }),
                )
            } else if query.contains("followOrganization") && !query.contains("unfollowOrganization") {
                (
                    200,
                    serde_json::json!({
                        "data": { "followOrganization": { "organization": { "viewerIsFollowing": true } } }
                    }),
                )
            } else {
                (
                    200,
                    serde_json::json!({
                        "data": { "unfollowOrganization": { "organization": { "viewerIsFollowing": false } } }
                    }),
                )
            }
        })
        .await;

        assert!(
            check_org_following_with_base("tok", "stablyai", Some(&base))
                .await
                .unwrap()
        );
        assert!(
            !check_org_following_with_base("tok", "otherorg", Some(&base))
                .await
                .unwrap()
        );

        mutate_org_follow_with_base("tok", "stablyai", true, Some(&base))
            .await
            .unwrap();
        mutate_org_follow_with_base("tok", "stablyai", false, Some(&base))
            .await
            .unwrap();

        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 6);
        assert_eq!(
            calls[3].pointer("/variables/id").and_then(|v| v.as_str()),
            Some("ORG_NODE_1")
        );
    }

    #[tokio::test]
    async fn test_org_follow_rejects_invalid_names_without_network() {
        let (base, seen) = spawn_org_graphql_mock(|_| (200, serde_json::json!({}))).await;
        for bad in ["", "../evil", "foo/bar"] {
            assert!(check_org_following_with_base("tok", bad, Some(&base))
                .await
                .is_err());
            assert!(mutate_org_follow_with_base("tok", bad, true, Some(&base))
                .await
                .is_err());
        }
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn test_format_insufficient_scope_error_extracts_actual_scopes() {
        let org_err = format_insufficient_scope_error(
            "查询组织关注状态",
            "Your token has not been granted the required scopes to execute this query. The 'organization' field requires one of the following scopes: ['read:org'].",
        );
        assert!(org_err.contains("read:org"));
        assert!(!org_err.contains("缺少 user 权限"));

        let multi_err = format_insufficient_scope_error(
            "查询组织关注状态",
            "The 'viewerIsFollowing' field requires one of the following scopes: ['read:user', 'user'].",
        );
        assert!(multi_err.contains("read:user, user"));

        let user_err = format_insufficient_scope_error(
            "关注组织",
            "The 'followOrganization' field requires one of the following scopes: ['user'].",
        );
        assert!(user_err.contains("缺少 user 权限"));

        let fallback = format_insufficient_scope_error("查询组织关注状态", "Custom scope failure");
        assert!(fallback.contains("Custom scope failure"));
        assert!(!fallback.contains("缺少 user 权限"));
    }

    #[tokio::test]
    async fn test_check_org_following_surfaces_read_org_insufficient_scopes() {
        let (base, _seen) = spawn_org_graphql_mock(|_| {
            (
                200,
                serde_json::json!({
                    "errors": [{
                        "type": "INSUFFICIENT_SCOPES",
                        "message": "Your token has not been granted the required scopes to execute this query. The 'organization' field requires one of the following scopes: ['read:org']."
                    }]
                }),
            )
        })
        .await;

        let err = check_org_following_with_base("tok", "spacedriveapp", Some(&base))
            .await
            .expect_err("INSUFFICIENT_SCOPES must surface error");
        assert!(err.contains("查询组织关注状态"));
        assert!(err.contains("read:org"));
        assert!(!err.contains("缺少 user 权限"));
    }

    #[tokio::test]
    async fn test_org_graphql_403_surfaces_read_org_and_user_not_user_follow() {
        let (base, _seen) = spawn_org_graphql_mock(|_| {
            (
                403,
                serde_json::json!({ "message": "Resource not accessible by integration" }),
            )
        })
        .await;

        let err = check_org_following_with_base("tok", "spacedriveapp", Some(&base))
            .await
            .expect_err("HTTP 403 must surface error");
        assert!(err.contains("read:org"));
        assert!(err.contains("user"));
        assert!(!err.contains("user:follow"));
    }
}
