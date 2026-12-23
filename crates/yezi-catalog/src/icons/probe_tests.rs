use super::*;

#[test]
fn short_probe_timeouts_survive_default_api_settings() {
    use std::time::Duration;
    assert_eq!(simple_icon_timeout(), Duration::from_millis(1500));
    assert_eq!(branch_probe_timeout(), Duration::from_secs(5));
    assert_eq!(trees_timeout(), Duration::from_secs(12));
}

#[test]
fn test_derive_slugs() {
    assert_eq!(
        derive_slugs("SeriousSamClassic-VK"),
        vec!["serioussamclassicvk", "serioussamclassic-vk"]
    );
    assert_eq!(derive_slugs("vscode"), vec!["vscode"]);
    assert!(derive_slugs("").is_empty());
    assert!(derive_slugs("###").is_empty());
}

#[test]
fn test_score_candidate_core() {
    assert!(score_candidate("assets/icon.png", Some(5000), "demo") >= 100);
    assert!(score_candidate("logo.svg", Some(2000), "demo") >= 90);
    assert_eq!(score_candidate("a.jpg", Some(5000), "demo"), -100);
    assert_eq!(
        score_candidate("node_modules/icon.png", Some(5000), "demo"),
        -100
    );
    assert_eq!(
        score_candidate("docs/screenshot.png", Some(5000), "demo"),
        -50
    );
    assert_eq!(score_candidate("x/icon.png", Some(100), "demo"), -100);
    assert!(
        score_candidate(
            "src/icons/monochrome/svg/vidicon-line.svg",
            Some(435),
            "duckstation"
        ) < 50
    );
}

#[test]
fn test_raw_url_shape() {
    assert_eq!(
        raw_url("o", "r", "main", "a/b.png"),
        "https://raw.githubusercontent.com/o/r/main/a/b.png"
    );
    assert_eq!(
        raw_url("o", "r", "main", "/a/b.png"),
        "https://raw.githubusercontent.com/o/r/main/a/b.png"
    );
}

#[test]
fn test_is_readme_body_image_path_segment() {
    // 正文图（排除）：文件名 stem 精确匹配（+复数）或 shields.io 域名。
    let body_true = [
        "https://raw.githubusercontent.com/o/r/main/docs/screenshot.png",
        "https://raw.githubusercontent.com/o/r/main/assets/preview.png",
        "https://raw.githubusercontent.com/o/r/main/assets/banner.svg",
        "https://img.shields.io/badge/build-passing-brightgreen",
        "https://raw.githubusercontent.com/o/r/main/docs/demo.gif",
        "assets/diagram.svg",
        "docs/architecture.png",
        "https://raw.githubusercontent.com/o/r/main/assets/cover.png",
        "https://github.com/o/r/actions/workflows/ci.yml/badge.svg",
        "assets/license.svg",
        "docs/screenshots.png",
        "assets/badges.svg",
        "assets/workflow.svg",
    ];
    for u in body_true {
        assert!(is_readme_body_image(u), "expected body image: {u}");
    }
    // trees 评分侧：png/svg/ico 文件形态的正文图吃 -50（与上表同源，取子集复核）。
    for p in [
        "docs/screenshot.png",
        "assets/preview.png",
        "assets/banner.svg",
        "assets/diagram.svg",
        "docs/architecture.png",
        "assets/cover.png",
        "assets/license.svg",
        "docs/screenshots.png",
    ] {
        assert_eq!(
            score_candidate(p, Some(5000), "demo"),
            -50,
            "score_candidate should penalize body file: {p}"
        );
    }

    // 合法 Logo（保留）：含关键词子串但 stem 非精确匹配，或 logo/icon 优先放行。
    let logo_false = [
        "https://raw.githubusercontent.com/o/r/main/assets/preview-logo.png",
        "https://raw.githubusercontent.com/o/r/main/assets/demo-icon.svg",
        "https://cdn.simpleicons.org/rust",
        "https://raw.githubusercontent.com/o/r/main/assets/logo.png",
        "https://raw.githubusercontent.com/o/r/main/res/icon.png",
        "https://raw.githubusercontent.com/o/r/main/assets/discover.png",
        "https://raw.githubusercontent.com/o/r/main/assets/badger.png",
        "https://raw.githubusercontent.com/o/r/main/assets/demonstration.svg",
        "https://raw.githubusercontent.com/o/r/main/assets/app-preview.png",
        "https://raw.githubusercontent.com/o/r/main/assets/my-screenshot-logo.png",
    ];
    for u in logo_false {
        assert!(!is_readme_body_image(u), "expected legit logo kept: {u}");
    }
    // 合法 Logo 在 trees 评分侧不吃 -50（以 preview-logo / discover 为代表）。
    assert_ne!(
        score_candidate("assets/preview-logo.png", Some(5000), "demo"),
        -50
    );
    assert_ne!(
        score_candidate("assets/discover.png", Some(5000), "demo"),
        -50
    );
}

#[test]
fn test_tree_body_caps_are_bounded() {
    assert_eq!(MAX_TREE_BYTES, 2 * 1024 * 1024);
    assert_eq!(MAX_TREE_NODES, 20_000);
}

#[test]
fn test_tree_body_within_cap_stops_at_limit() {
    assert!(tree_body_within_cap(0, 100, MAX_TREE_BYTES));
    assert!(tree_body_within_cap(MAX_TREE_BYTES - 1, 1, MAX_TREE_BYTES));
    assert!(!tree_body_within_cap(MAX_TREE_BYTES, 1, MAX_TREE_BYTES));
    assert!(!tree_body_within_cap(
        MAX_TREE_BYTES - 10,
        11,
        MAX_TREE_BYTES
    ));
    // 无长度声明的 chunked 分块同样逐块判定：模拟 3 块，前两块受理、第三块超限中断。
    let cap = 10usize;
    let mut acc = 0usize;
    for chunk in [4usize, 4, 4] {
        if !tree_body_within_cap(acc, chunk, cap) {
            acc = usize::MAX;
            break;
        }
        acc += chunk;
    }
    assert_eq!(acc, usize::MAX, "third chunk must abort, not buffer");
}

#[test]
fn test_is_terminal_http_miss_status_codes() {
    assert!(is_terminal_http_miss(reqwest::StatusCode::NOT_FOUND));
    assert!(is_terminal_http_miss(reqwest::StatusCode::GONE));
    assert!(!is_terminal_http_miss(reqwest::StatusCode::OK));
    assert!(!is_terminal_http_miss(reqwest::StatusCode::FORBIDDEN));
    assert!(!is_terminal_http_miss(
        reqwest::StatusCode::METHOD_NOT_ALLOWED
    ));
    assert!(!is_terminal_http_miss(
        reqwest::StatusCode::TOO_MANY_REQUESTS
    ));
    assert!(!is_terminal_http_miss(
        reqwest::StatusCode::INTERNAL_SERVER_ERROR
    ));
}

#[test]
fn test_normalize_probe_branches_falls_back_to_head() {
    assert_eq!(
        normalize_probe_branches(Some("main")),
        vec!["main".to_string()]
    );
    assert_eq!(
        normalize_probe_branches(Some("  master  ")),
        vec!["master".to_string()]
    );
    assert_eq!(normalize_probe_branches(Some("")), vec!["HEAD".to_string()]);
    assert_eq!(
        normalize_probe_branches(Some("   ")),
        vec!["HEAD".to_string()]
    );
    assert_eq!(normalize_probe_branches(None), vec!["HEAD".to_string()]);
}

#[tokio::test]
async fn slug_deadline_includes_stalled_range_body() {
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    async fn reply(listener: &tokio::net::TcpListener, headers: &[u8]) -> tokio::net::TcpStream {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut lines = BufReader::new(&mut socket).lines();
        while let Some(line) = lines.next_line().await.unwrap() {
            if line.is_empty() {
                break;
            }
        }
        socket.write_all(headers).await.unwrap();
        socket
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/slow.png", listener.local_addr().unwrap());
    let server = async {
        drop(reply(&listener, b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await);
        reply(&listener, b"HTTP/1.1 206 Partial Content\r\nContent-Type: image/png\r\nContent-Length: 400\r\n\r\n").await
    };
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let probe = verify_image(&client, &url, simple_icon_timeout());
    // join! keeps the open body socket alive while verify_image waits for bytes.
    let (_, hit) = tokio::time::timeout(Duration::from_secs(6), async {
        tokio::join!(server, probe)
    })
    .await
    .expect("the single-slug deadline must include body reads");
    assert!(hit.is_err());
}

#[tokio::test]
async fn test_verify_image_short_circuits_on_404_and_falls_back_on_405() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // 1. HEAD 返回 404 Not Found：verify_image 仅发送 1 次 HEAD 请求即短路返回 None。
    let listener_404 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr_404 = listener_404.local_addr().unwrap();
    let hits_404 = Arc::new(AtomicUsize::new(0));
    let hits_404_clone = hits_404.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener_404.accept().await {
            hits_404_clone.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
        }
    });

    let client = reqwest::Client::new();
    let url_404 = format!("http://{}/missing.svg", addr_404);
    let res_404 = verify_image(&client, &url_404, std::time::Duration::from_secs(2)).await;
    assert_eq!(res_404, Ok(None));
    assert_eq!(
        hits_404.load(Ordering::SeqCst),
        1,
        "404 on HEAD must short-circuit without Range GET or full GET"
    );

    // 2. HEAD 返回 405 Method Not Allowed：verify_image 回退 Range GET 验魔数命中。
    let listener_405 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr_405 = listener_405.local_addr().unwrap();
    let hits_405 = Arc::new(AtomicUsize::new(0));
    let hits_405_clone = hits_405.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener_405.accept().await {
            let n = hits_405_clone.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            if n == 0 {
                let _ = sock
                    .write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            } else {
                let mut body = b"\x89PNG\r\n\x1a\n".to_vec();
                body.resize(400, 0u8);
                let header = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(header.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            }
        }
    });

    let url_405 = format!("http://{}/icon.png", addr_405);
    let res_405 = verify_image(&client, &url_405, std::time::Duration::from_secs(2)).await;
    assert!(
        matches!(res_405, Ok(Some(_))),
        "405 on HEAD must fall back to Range GET"
    );
    assert_eq!(
        hits_405.load(Ordering::SeqCst),
        2,
        "HEAD (405) + Range GET (206) = 2 requests, no 3rd full GET"
    );
}

/// 只有看完文件树才能断定没有图标；请求失败不算，下次还要再查。
#[tokio::test]
async fn tree_lookup_tells_no_icon_apart_from_a_failed_request() {
    use crate::test_support::{serve_concurrent, Reply};
    let srv = serve_concurrent(|raw| async move {
        let tree = |files: Vec<serde_json::Value>| {
            Reply::ok(serde_json::json!({ "tree": files }).to_string())
        };
        let file = |path: &str| serde_json::json!({"path": path, "type": "blob", "size": 9_000});
        match raw.split('/').nth(3).unwrap() {
            "found" => tree(vec![file("src/main.rs"), file("assets/icon.png")]),
            "none" => tree(vec![file("src/main.rs")]),
            "crowded" => tree(vec![file("assets/icon.png"); MAX_TREE_NODES + 1]),
            "heavy" => Reply::ok("x".repeat(MAX_TREE_BYTES + 1)),
            "truncated" => Reply::ok(r#"{"tree":[],"truncated":true}"#),
            "broken" => Reply::ok("not json"),
            "missing" => Reply::status("404 Not Found"),
            "expired" => Reply::status("401 Unauthorized"),
            "limited" => Reply::status("403 Forbidden"),
            _ => Reply::status("502 Bad Gateway"),
        }
    })
    .await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let headers = HeaderMap::new();
    let lookup = |repo: &'static str| {
        let (client, headers, base) = (&client, &headers, &srv.base);
        async move {
            probe_trees_once(client, headers, base, "acme", repo, "main")
                .await
                .map(|icon| icon.map(|icon| icon.url))
        }
    };
    assert_eq!(
        lookup("found").await,
        Ok(Some(
            "https://raw.githubusercontent.com/acme/found/main/assets/icon.png".into()
        ))
    );
    assert_eq!(lookup("none").await, Ok(None));
    for repo in [
        "crowded",
        "heavy",
        "truncated",
        "broken",
        "missing",
        "expired",
        "limited",
        "down",
    ] {
        assert_eq!(lookup(repo).await, Err(ProbeUnchecked), "{repo}");
    }
}
