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
        "latestRelease": null, "defaultBranchRef": {"name": "trunk"}, "licenseInfo": {"key": "mit", "spdxId": "MIT"},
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
            ..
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
async fn logged_in_repos_with_an_etag_join_the_same_request() {
    let srv = mock(json_reply(json!({
        "data": {"r0": node("one"), "r1": node("warm"), "r2": node("three")}
    })))
    .await;
    let warm = RepoFetchRequest {
        cached_etag: Some("\"rest\"".into()),
        cached_payload: Some(rest_body("warm").to_string()),
        ..cold("warm")
    };
    let out = fetch(&srv, Some(TOKEN), vec![cold("one"), warm, cold("three")]).await;
    assert_eq!(names(&out), [Some("one"), Some("warm"), Some("three")]);
    assert_eq!(traffic(&srv), (1, vec![]));
    assert!(!out[1].as_ref().unwrap().is_stale);
}

/// 按请求变量回显仓库名；含 `down` 的一组返回 502。
#[tokio::test]
async fn full_board_is_queried_in_groups_and_one_failed_group_stays_alone() {
    let srv = serve_concurrent(|raw| async move {
        let sent: Value = serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
        let vars = sent["variables"].as_object().unwrap();
        if vars.values().any(|name| name == "down") {
            return Reply::status("502 Bad Gateway");
        }
        let data: serde_json::Map<String, Value> = (0..vars.len() / 2)
            .map(|i| {
                (
                    format!("r{i}"),
                    node(vars[&format!("n{i}")].as_str().unwrap()),
                )
            })
            .collect();
        Reply::ok(json!({ "data": data }).to_string())
    })
    .await;
    let mut repos: Vec<String> = (0..25).map(|i| format!("repo-{i}")).collect();
    repos[12] = "down".into();
    let out = fetch(&srv, Some(TOKEN), repos.iter().map(|r| cold(r)).collect()).await;
    assert_eq!(srv.hits(), 3);
    let expected: Vec<_> = repos
        .iter()
        .enumerate()
        .map(|(i, repo)| (!(10..20).contains(&i)).then_some(repo.as_str()))
        .collect();
    assert_eq!(names(&out), expected);
}

#[tokio::test]
async fn latest_release_files_settle_platforms_with_the_same_request() {
    let release = |more: bool, files: &[(&str, u64)]| {
        let nodes: Vec<_> = files
            .iter()
            .map(|(name, size)| json!({"name": name, "size": size}))
            .collect();
        json!({"tagName": " v3 ", "releaseAssets": {"pageInfo": {"hasNextPage": more}, "nodes": nodes}})
    };
    let with = |repo: &str, latest: Value| {
        let mut row = node(repo);
        row["latestRelease"] = latest;
        row
    };
    const BIG: u64 = 9_000_000;
    let srv = mock(json_reply(json!({"data": {
        "r0": with("app", release(false, &[("tool-setup.exe", BIG), ("tool.dmg", BIG)])),
        "r1": with("library", Value::Null),
        "r2": with("source", release(false, &[("checksums.txt", 100)])),
        "r3": with("huge", release(true, &[("tool-setup.exe", BIG)])),
    }})))
    .await;
    let repos = ["app", "library", "source", "huge"];
    let out = fetch(&srv, Some(TOKEN), repos.into_iter().map(cold).collect()).await;
    let seen: Vec<_> = out
        .iter()
        .map(|row| {
            let row = row.as_ref().unwrap();
            let Some(RepoCacheWrite::Seed {
                confirmed_other, ..
            }) = row.cache_write
            else {
                panic!("missing seed")
            };
            let core = &row.item.core;
            (
                core.latest_version.as_str(),
                core.platforms.join(","),
                confirmed_other,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("v3", "windows,macos".to_string(), false),
            ("latest", String::new(), true),
            ("v3", String::new(), true),
            // 清单不完整：版本可用，平台留给单仓查询。
            ("v3", String::new(), false),
        ]
    );
    assert_eq!(traffic(&srv), (1, vec![]));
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
async fn aliases_without_a_verdict_show_old_data_and_leave_the_rest_alone() {
    let srv = mock(json_reply(json!({
        "data": {"r0": node("one"), "r1": null, "r2": node("partial")},
        "errors": [
            {"type": "FORBIDDEN", "path": ["r1"], "message": "SAML enforcement"},
            {"path": ["r2", "licenseInfo"], "message": "Something went wrong"}
        ]
    })))
    .await;
    let partial = RepoFetchRequest {
        cached_payload: Some(rest_body("partial").to_string()),
        ..cold("partial")
    };
    let out = fetch(&srv, Some(TOKEN), vec![cold("one"), cold("saml"), partial]).await;
    assert_eq!(names(&out), [Some("one"), None, Some("partial")]);
    assert!(matches!(out[1], Err(RepoFetchError::Unavailable)));
    let stale = |i: usize| out[i].as_ref().unwrap().is_stale;
    assert!(!stale(0) && stale(2));
    assert_eq!(traffic(&srv), (1, vec![]));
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
async fn timed_out_batch_respects_the_budget_and_shows_old_data() {
    let srv = serve_concurrent(|_| std::future::pending::<Reply>()).await;
    let started = std::time::Instant::now();
    let known = RepoFetchRequest {
        cached_payload: Some(rest_body("known").to_string()),
        ..cold("known")
    };
    let out = CatalogService::new_empty()
        .fetch_online_repos(
            Some(TOKEN),
            Duration::from_secs(1),
            vec![cold("one"), known],
            Some(&srv.base),
        )
        .await;
    assert_eq!(names(&out), [None, Some("known")]);
    assert_eq!(traffic(&srv), (1, vec![]));
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn failed_or_limited_batch_shows_old_data_without_another_request() {
    let replies: [fn() -> Reply; 9] = [
        || Reply::status("502 Bad Gateway"),
        || Reply::status("403 Forbidden").body(r#"{"message":"Resource not accessible"}"#),
        || Reply::ok("not json"),
        || Reply::ok(r#"{"data":null,"errors":[{"message":"Something went wrong"}]}"#),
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
    let mut replies = read_repo_replies::<RepoNode>(&json!({"data": {"r0": private}}), 2);
    // 响应缺少的别名没有结论。
    assert!(matches!(replies.pop(), Some(RepoReply::Unavailable)));
    let Some(RepoReply::Found(node)) = replies.pop() else {
        panic!("missing repository")
    };
    let (payload, _) = node.into_rest_payload();
    assert!(!repo_payload_is_public(&payload));
    assert_eq!(
        yezi_model::github_meta::repo_json_is_private(&payload),
        Some(true)
    );
    let card = CatalogService::parse_summary_from_repo_json("acme", "secret", &payload, None);
    assert_eq!(card.unwrap().core.license, "unknown");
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
    assert!(srv.hits() <= REPO_CONCURRENCY);
}
