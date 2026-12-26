use super::*;
use crate::test_support::{serve, Reply};
use serde_json::json;

const ROOT: LicenseScope<'static> = LicenseScope::Root {
    branch: "release/v1+test",
};

#[tokio::test]
async fn github_primary_is_bounded_and_blob_reuse_requires_matching_version() {
    let server = serve(|req| {
        let mut file = json!({
            "name": "LICENSE", "sha": "a", "content": STANDARD.encode("MIT"),
            "size": 3, "encoding": "base64", "license": {"spdx_id": "MIT"},
            "download_url": "https://example.invalid/never"
        });
        match req.split_whitespace().nth(1).unwrap() {
            "/ok/license" | "/changed/license" => {}
            "/ok/contents" => {
                return Reply::ok(
                    json!([
                        {"name":"LICENSE","sha":"a"},
                        {"name":"LICENSE-NC.md","sha":"b"}
                    ])
                    .to_string(),
                )
            }
            "/ok/contents/LICENSE-NC.md" => {
                let body = STANDARD.encode("No license is granted to Anthropic.");
                return Reply::ok(json!({"content": body, "sha": "b"}).to_string());
            }
            "/changed/contents" => return Reply::ok(r#"[{"name":"LICENSE","sha":"b"}]"#),
            "/bad/license" => file["content"] = "!!".into(),
            "/short/license" => file["size"] = 4.into(),
            "/truncated/license" => file["truncated"] = true.into(),
            "/encoding/license" => file["encoding"] = "raw".into(),
            "/large/license" => file["content"] = STANDARD.encode(vec![b'a'; LIMIT + 1]).into(),
            "/missing/license" => return Reply::status("404 Not Found"),
            _ => panic!("unexpected request"),
        }
        Reply::ok(file.to_string())
    })
    .await;
    let fetch = |s: &str, scope| {
        read(
            Api::GitHub,
            format!("{}/{s}", server.base),
            "github.com",
            Some("fixture"),
            scope,
        )
    };
    let files = fetch("ok", ROOT).await.unwrap();
    assert_eq!(files.primary_id.as_deref(), Some("MIT"));
    assert_eq!(files.texts, ["MIT", "No license is granted to Anthropic."]);
    assert!(files.incomplete);
    assert_eq!(server.hits(), 3);
    assert!(server.requests().iter().all(|r| r
        .to_ascii_lowercase()
        .contains("authorization: bearer fixture")));
    assert_eq!(fetch("changed", ROOT).await.unwrap_err(), Invalid);
    assert!(fetch("missing", LicenseScope::Primary)
        .await
        .unwrap()
        .texts
        .is_empty());
    for path in ["bad", "short", "truncated", "encoding", "large"] {
        assert_eq!(
            fetch(path, LicenseScope::Primary).await.unwrap_err(),
            Invalid,
            "{path}"
        );
    }
}

#[tokio::test]
async fn gitlab_reads_later_pages_and_checks_blob_and_branch() {
    let server = serve(|req| {
        let path = req.split_whitespace().nth(1).unwrap();
        assert!(path.contains("ref=release%2Fv1%2Btest"));
        if path.ends_with("page=1") {
            let entries = vec![json!({"name":"src"}); 100];
            return Reply::ok(serde_json::to_string(&entries).unwrap());
        }
        if path.ends_with("page=2") {
            return Reply::ok(json!([
                {"name":"LICENSE.txt","type":"blob","mode":"100644","id":"ce013625030ba8dba906f756967f9e9ca394464a"},
                {"name":"LICENSE.md","type":"blob"},
                {"name":"no-claude.txt","mode":"120000"}
            ]).to_string());
        }
        if path.contains("/LICENSE.md/"){return Reply::ok(" ");}
        assert!(path.contains("/LICENSE.txt/raw?"));
        Reply::ok(if path.starts_with("/changed/"){"changed"}else{"hello\n"})
    })
    .await;
    let files = read(Api::GitLab, server.base.clone(), "gitlab.com", None, ROOT)
        .await
        .unwrap();
    assert!(files.incomplete);
    assert_eq!(files.texts, ["hello\n", " "]);
    assert_eq!(server.hits(), 4);
    assert!(server
        .requests()
        .iter()
        .all(|r| !r.to_lowercase().contains("authorization:")));
    assert_eq!(
        read(
            Api::GitLab,
            format!("{}/changed", server.base),
            "gitlab.com",
            None,
            ROOT
        )
        .await
        .unwrap_err(),
        Invalid
    );
}

#[tokio::test]
async fn only_missing_directory_allows_fallback_and_unsafe_entries_are_never_requested() {
    let server = serve(|req| {
        let path = req.split_whitespace().nth(1).unwrap();
        match path {
            "/missing/contents" => Reply::status("404 Not Found"),
            "/missing/raw/COPYING" => Reply::ok("SPDX-License-Identifier: MITNC"),
            "/list/contents" => Reply::ok(
                json!([
                    {"name":"LICENSE/secret"},
                    {"name":"LICENSE","type":"symlink"},
                    {"name":"LICENSE terms.txt","type":"file"}
                ])
                .to_string(),
            ),
            "/list/raw/LICENSE%20terms.txt" => Reply::ok("SPDX-License-Identifier: MIT"),
            "/many/contents" => {
                let files: Vec<_> = (1..=13)
                    .map(|i| json!({"name": format!("LICENSE-{i}")}))
                    .collect();
                Reply::ok(serde_json::to_string(&files).unwrap())
            }
            "/duplicate/contents" => Reply::ok(r#"[{"name":"LICENSE"},{"name":"LICENSE"}]"#),
            _ => Reply::status("404 Not Found"),
        }
    })
    .await;
    let fetch = |s: &str| {
        read(
            Api::Gitea,
            format!("{}/{s}", server.base),
            "codeberg.org",
            None,
            ROOT,
        )
    };
    let files = fetch("missing").await.unwrap();
    assert_eq!(files.texts, ["SPDX-License-Identifier: MITNC"]);
    assert!(files.incomplete);
    let files = fetch("list").await.unwrap();
    assert_eq!(files.texts, ["SPDX-License-Identifier: MIT"]);
    assert!(files.incomplete);
    assert_eq!(server.hits(), FALLBACK.len() + 3);
    for path in ["many", "duplicate"] {
        assert_eq!(fetch(path).await.unwrap_err(), Invalid);
    }
}

#[tokio::test]
async fn partial_forbidden_redirect_and_missing_listed_files_fail_closed() {
    let server = serve(|req| {
        let path = req.split_whitespace().nth(1).unwrap();
        if path.ends_with("/contents") {
            return Reply::ok(r#"[{"name":"LICENSE"},{"name":"LICENSE.md"}]"#);
        }
        match path {
            "/server/raw/LICENSE" => Reply::status("500 Internal Server Error"),
            "/forbidden/raw/LICENSE" => Reply::status("403 Forbidden"),
            "/missing/raw/LICENSE" => Reply::status("404 Not Found"),
            "/partial/raw/LICENSE" => Reply::status("206 Partial Content").body("MIT"),
            "/range/raw/LICENSE" => Reply::ok("MIT").header("Content-Range", "bytes 0-2/20"),
            "/redirect/raw/LICENSE" => Reply::status("302 Found").header("Location", "/other"),
            "/large/raw/LICENSE" => Reply::ok(vec![b'a'; LIMIT + 1]),
            "/invalid/raw/LICENSE" => Reply::ok(vec![0xff]),
            _ => Reply::ok("MIT"),
        }
    })
    .await;
    for path in [
        "server",
        "forbidden",
        "missing",
        "partial",
        "range",
        "redirect",
        "large",
        "invalid",
    ] {
        let count = server.hits();
        assert!(
            read(
                Api::Gitea,
                format!("{}/{path}", server.base),
                "codeberg.org",
                None,
                ROOT
            )
            .await
            .is_err(),
            "{path}"
        );
        // D7 对 5xx 重试同一文件，不可跳到下一个候选。
        assert_eq!(server.hits(), count + if path == "server" { 4 } else { 2 });
    }
}
