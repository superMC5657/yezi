use super::*;
use crate::test_support::{serve_concurrent, Reply, TestServer};
use yezi_net::{events::EventHub, RuntimeSignals};

const TOKEN: &str = "synthetic-batch-credential";
const BUDGET: Duration = Duration::from_secs(5);

fn cold(repo: &str) -> RepoFetchRequest {
    RepoFetchRequest {
        owner: "acme".into(),
        repo: repo.into(),
        pre_confirmed: Some(String::new()),
        cached_etag: None,
        cached_payload: None,
    }
}

fn rest_body(repo: &str) -> Value {
    json!({
        "name": repo, "description": "A video tool", "stargazers_count": 12, "forks_count": 3,
        "homepage": "https://acme.test", "private": false, "visibility": "public",
        "default_branch": "trunk", "license": {"key": "mit", "spdx_id": "MIT"},
        "topics": ["file", "manager"],
    })
}

fn node(repo: &str) -> Value {
    json!({
        "name": repo, "description": "A video tool", "stargazerCount": 12, "forkCount": 3,
        "homepageUrl": "https://acme.test", "isPrivate": false, "visibility": "PUBLIC",
        "defaultBranchRef": {"name": "trunk"}, "licenseInfo": {"key": "mit", "spdxId": "MIT"},
        "repositoryTopics": {"nodes": [{"topic": {"name": "manager"}}, {"topic": {"name": "file"}}]},
    })
}

fn is_graphql(raw: &str) -> bool {
    raw.starts_with("POST /graphql ")
}

/// GraphQL 固定回 `reply`；REST 对任意仓库回 200（带 ETag），命中 `If-None-Match` 时回 304。
async fn mock(reply: impl Fn() -> Reply + Send + Sync + 'static) -> TestServer {
    serve_concurrent(move |raw| {
        let response = if is_graphql(&raw) {
            reply()
        } else if raw.to_ascii_lowercase().contains("if-none-match:") {
            Reply::status("304 Not Modified")
        } else {
            let path = raw.split_whitespace().nth(1).unwrap();
            let repo = path.rsplit('/').next().unwrap();
            Reply::ok(rest_body(repo).to_string()).header("ETag", "\"rest\"")
        };
        async move { response }
    })
    .await
}

fn json_reply(body: Value) -> impl Fn() -> Reply + Send + Sync + 'static {
    move || Reply::ok(body.to_string())
}

/// `(GraphQL 请求数, 按路径排序的 REST 请求)`。
fn traffic(srv: &TestServer) -> (usize, Vec<String>) {
    let (graphql, rest): (Vec<_>, Vec<_>) = srv.requests().into_iter().partition(|r| is_graphql(r));
    let mut paths: Vec<_> = rest
        .iter()
        .map(|r| r.split_whitespace().nth(1).unwrap().to_string())
        .collect();
    paths.sort();
    (graphql.len(), paths)
}

async fn fetch(
    srv: &TestServer,
    token: Option<&str>,
    requests: Vec<RepoFetchRequest>,
) -> Vec<RepoFetchResult> {
    CatalogService::new_empty()
        .fetch_online_repos(token, BUDGET, requests, Some(&srv.base))
        .await
}

fn names(results: &[RepoFetchResult]) -> Vec<Option<&str>> {
    results
        .iter()
        .map(|r| r.as_ref().ok().map(|out| out.item.core.repo.as_str()))
        .collect()
}

#[tokio::test]
async fn logged_in_cold_repos_share_one_graphql_request_and_match_rest_cards() {
    let srv = mock(json_reply(json!({
        "data": {"r0": node("one"), "r1": node("two"), "r2": node("three")}
    })))
    .await;
    let batch = vec![cold("one"), cold("two"), cold("three")];
    let graphql = fetch(&srv, Some(TOKEN), batch.clone()).await;
    assert_eq!(traffic(&srv), (1, vec![]));
    let raw = srv.requests().remove(0);
    assert!(raw
        .to_ascii_lowercase()
        .contains(&format!("authorization: bearer {TOKEN}")));
    let sent: Value = serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(sent["variables"]["o2"], "acme");
    assert_eq!(sent["variables"]["n2"], "three");
    assert!(
        !sent["query"].as_str().unwrap().contains("acme"),
        "坐标只经变量传入"
    );

    let rest = fetch(&srv, None, batch).await;
    for (a, b) in graphql.iter().zip(&rest) {
        let (a, b) = (a.as_ref().unwrap(), b.as_ref().unwrap());
        assert_eq!(
            serde_json::to_value(&a.item).unwrap(),
            serde_json::to_value(&b.item).unwrap()
        );
        assert!(a.is_explicitly_public && !a.is_stale);
        let Some(RepoCacheWrite::Seed {
            url,
            payload: seeded,
        }) = &a.cache_write
        else {
            panic!("missing seed")
        };
        let Some(RepoCacheWrite::Validated {
            url: rest_url,
            payload: rest_text,
            ..
        }) = &b.cache_write
        else {
            panic!("missing ETag")
        };
        assert_eq!(url, rest_url);
        assert_eq!(
            serde_json::from_str::<Value>(seeded).unwrap(),
            serde_json::from_str::<Value>(rest_text).unwrap()
        );
    }
}

#[tokio::test]
async fn etag_repos_stay_on_conditional_rest_and_keep_their_position() {
    let srv = mock(json_reply(json!({
        "data": {"r0": node("one"), "r1": node("three")}
    })))
    .await;
    let warm = RepoFetchRequest {
        cached_etag: Some("\"rest\"".into()),
        cached_payload: Some(rest_body("warm").to_string()),
        ..cold("warm")
    };
    let out = fetch(&srv, Some(TOKEN), vec![cold("one"), warm, cold("three")]).await;
    assert_eq!(names(&out), [Some("one"), Some("warm"), Some("three")]);
    assert_eq!(traffic(&srv), (1, vec!["/repos/acme/warm".to_string()]));
    let warm = out[1].as_ref().unwrap();
    assert!(warm.touched_url.is_some() && warm.cache_write.is_none());
}

#[tokio::test]
async fn anonymous_repos_never_reach_graphql() {
    let srv = mock(|| panic!("anonymous GraphQL request")).await;
    for token in [None, Some("  ")] {
        let out = fetch(&srv, token, vec![cold("one"), cold("two")]).await;
        assert_eq!(names(&out), [Some("one"), Some("two")]);
        assert!(out[0].as_ref().unwrap().cache_write.is_some());
    }
    assert_eq!(traffic(&srv).0, 0);
    assert_eq!(traffic(&srv).1.len(), 4);
}

#[tokio::test]
async fn missing_repo_fails_alone_without_a_second_request() {
    let missing =
        |alias: &str| json!({"type": "NOT_FOUND", "path": [alias], "message": "Could not resolve"});
    let srv = mock(json_reply(json!({
        "data": {"r0": node("one"), "r1": null, "r2": null, "r3": node("four")},
        "errors": [missing("r1"), missing("r2")]
    })))
    .await;
    let known = RepoFetchRequest {
        cached_payload: Some(rest_body("known").to_string()),
        ..cold("known")
    };
    let out = fetch(
        &srv,
        Some(TOKEN),
        vec![cold("one"), cold("gone"), known, cold("four")],
    )
    .await;
    assert_eq!(names(&out), [Some("one"), None, None, Some("four")]);
    assert!(matches!(out[2], Err(RepoFetchError::NotFound)));
    assert_eq!(traffic(&srv), (1, vec![]));
}

#[tokio::test]
async fn aliases_without_a_verdict_fall_back_to_rest_individually() {
    let srv = mock(json_reply(json!({
        "data": {"r0": node("one"), "r1": null, "r2": node("partial")},
        "errors": [
            {"type": "FORBIDDEN", "path": ["r1"], "message": "SAML enforcement"},
            {"path": ["r2", "licenseInfo"], "message": "Something went wrong"}
        ]
    })))
    .await;
    let out = fetch(
        &srv,
        Some(TOKEN),
        vec![cold("one"), cold("saml"), cold("partial")],
    )
    .await;
    assert_eq!(names(&out), [Some("one"), Some("saml"), Some("partial")]);
    assert_eq!(
        traffic(&srv),
        (
            1,
            vec!["/repos/acme/partial".into(), "/repos/acme/saml".into()]
        )
    );
    assert!(out[2].as_ref().unwrap().cache_write.is_some());
}

#[tokio::test]
async fn graphql_headers_do_not_replace_the_rest_quota() {
    let srv = mock(|| {
        Reply::ok(json!({"data": {"r0": node("one")}}).to_string())
            .header("X-RateLimit-Limit", "5000")
            .header("X-RateLimit-Remaining", "3")
    })
    .await;
    let (quota_tx, mut quota_rx) = tokio::sync::mpsc::unbounded_channel();
    let (auth_tx, _auth_rx) = tokio::sync::mpsc::unbounded_channel();
    let signals =
        RuntimeSignals::with_channels(std::sync::Arc::new(EventHub::default()), quota_tx, auth_tx);
    signals.replace_oauth_session(Some(TOKEN));
    let out = signals
        .scope(fetch(&srv, Some(TOKEN), vec![cold("one")]))
        .await;
    assert_eq!(names(&out), [Some("one")]);
    assert_eq!(traffic(&srv), (1, vec![]));
    assert!(quota_rx.try_recv().is_err());
}

#[tokio::test]
async fn unauthorized_batch_reports_expiry_once_and_sends_nothing_else() {
    let srv = mock(|| Reply::status("401 Unauthorized")).await;
    let (quota_tx, _quota_rx) = tokio::sync::mpsc::unbounded_channel();
    let (auth_tx, mut auth_rx) = tokio::sync::mpsc::unbounded_channel();
    let signals =
        RuntimeSignals::with_channels(std::sync::Arc::new(EventHub::default()), quota_tx, auth_tx);
    signals.replace_oauth_session(Some(TOKEN));
    let out = signals
        .scope(fetch(&srv, Some(TOKEN), vec![cold("one"), cold("two")]))
        .await;
    assert_eq!(names(&out), [None, None]);
    assert_eq!(traffic(&srv), (1, vec![]));
    assert!(auth_rx.try_recv().is_ok());
    assert!(auth_rx.try_recv().is_err());
}

#[tokio::test]
async fn failed_batch_falls_back_to_rest() {
    let replies: [fn() -> Reply; 4] = [
        || Reply::status("502 Bad Gateway"),
        || Reply::status("403 Forbidden").body(r#"{"message":"Resource not accessible"}"#),
        || Reply::ok("not json"),
        || Reply::ok(r#"{"data":null,"errors":[{"message":"Something went wrong"}]}"#),
    ];
    for reply in replies {
        let srv = mock(reply).await;
        let out = fetch(&srv, Some(TOKEN), vec![cold("one"), cold("two")]).await;
        assert_eq!(names(&out), [Some("one"), Some("two")]);
        assert_eq!(
            traffic(&srv),
            (1, vec!["/repos/acme/one".into(), "/repos/acme/two".into()])
        );
    }
}

#[tokio::test]
async fn timed_out_batch_respects_the_budget_then_falls_back_to_rest() {
    let srv = serve_concurrent(|raw| async move {
        if is_graphql(&raw) {
            std::future::pending::<()>().await;
        }
        Reply::ok(rest_body("one").to_string())
    })
    .await;
    let started = std::time::Instant::now();
    let out = CatalogService::new_empty()
        .fetch_online_repos(
            Some(TOKEN),
            Duration::from_secs(1),
            vec![cold("one")],
            Some(&srv.base),
        )
        .await;
    assert_eq!(names(&out), [Some("one")]);
    assert_eq!(traffic(&srv), (1, vec!["/repos/acme/one".into()]));
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn rate_limited_batch_is_neither_retried_nor_moved_to_rest() {
    let replies: [fn() -> Reply; 5] = [
        || Reply::status("429 Too Many Requests"),
        || Reply::status("403 Forbidden").header("Retry-After", "60"),
        || Reply::status("403 Forbidden").header("X-RateLimit-Remaining", "0"),
        || {
            Reply::status("403 Forbidden")
                .body(r#"{"message":"You have exceeded a secondary rate limit."}"#)
        },
        || Reply::ok(r#"{"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#),
    ];
    for reply in replies {
        let srv = mock(reply).await;
        let known = RepoFetchRequest {
            cached_payload: Some(rest_body("known").to_string()),
            ..cold("known")
        };
        let out = fetch(&srv, Some(TOKEN), vec![cold("one"), known]).await;
        assert_eq!(names(&out), [None, Some("known")]);
        assert!(out[1].as_ref().unwrap().is_stale);
        assert_eq!(traffic(&srv), (1, vec![]));
    }
}

#[test]
fn private_nodes_and_empty_repositories_keep_rest_semantics() {
    let mut private = node("secret");
    private["isPrivate"] = json!(true);
    private["visibility"] = json!("INTERNAL");
    private["defaultBranchRef"] = Value::Null;
    private["licenseInfo"] = json!({"key": "other", "spdxId": "NOASSERTION"});
    private["description"] = Value::Null;
    let replies = read_repo_replies(&json!({"data": {"r0": private}}), 2);
    let RepoReply::Found(payload) = &replies[0] else {
        panic!("{replies:?}")
    };
    assert!(!repo_payload_is_public(payload));
    assert_eq!(
        yezi_model::github_meta::repo_json_is_private(payload),
        Some(true)
    );
    let card = CatalogService::parse_summary_from_repo_json("acme", "secret", payload, None);
    assert_eq!(card.unwrap().core.license, "unknown");
    // 响应缺少的别名没有结论。
    assert_eq!(replies[1], RepoReply::Unresolved);
}

#[tokio::test]
async fn mixed_batches_stop_queued_rest_after_unauthorized_or_rate_limit() {
    for status in ["401 Unauthorized", "429 Too Many Requests", "200 OK"] {
        let srv = serve_concurrent(move |raw| async move {
            if is_graphql(&raw) {
                return Reply::status(status).body(r#"{"message":"secondary rate limit"}"#);
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
            Reply::status("304 Not Modified")
        })
        .await;
        let mut requests = vec![cold("cold")];
        requests.extend((0..39).map(|i| RepoFetchRequest {
            cached_etag: Some("old".into()),
            cached_payload: Some(rest_body("warm").to_string()),
            ..cold(&format!("warm-{i}"))
        }));
        let out = fetch(&srv, Some(TOKEN), requests).await;
        assert_eq!(out.len(), 40);
        assert!(out[0].is_err());
        assert!(out[1..].iter().all(Result::is_ok));
        assert!(out.last().unwrap().as_ref().unwrap().is_stale);
        assert!(traffic(&srv).1.len() <= REPO_REST_CONCURRENCY);
    }
}

#[tokio::test]
async fn rest_rate_limit_stops_queued_anonymous_requests() {
    let srv = serve_concurrent(|_| async { Reply::status("429 Too Many Requests") }).await;
    let out = fetch(
        &srv,
        None,
        (0..30).map(|i| cold(&format!("r{i}"))).collect(),
    )
    .await;
    assert_eq!(out.len(), 30);
    assert!(srv.hits() <= REPO_REST_CONCURRENCY);
}
