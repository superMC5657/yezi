use super::CachedEtagPayload;
use crate::github::developer_starred::test_support::*;
use std::collections::HashMap;
#[tokio::test]
async fn test_profile_fetch_sends_if_none_match() {
    let mut routes = HashMap::new();
    routes.insert(
        "/users/someone".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: Some("\"user-etag-1\"".to_string()),
            body: user_json("someone"),
            honor_inm: None,
        },
    );
    routes.insert(
        "/users/someone/repos?sort=updated&per_page=100".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: Some("\"repos-etag-1\"".to_string()),
            body: repos_json(),
            honor_inm: None,
        },
    );
    let srv = spawn_mock(routes).await;
    let svc = test_service();
    let user_cache = CachedEtagPayload {
        etag: Some("\"cached-user-etag\"".to_string()),
        payload: None,
    };
    let repos_cache = CachedEtagPayload {
        etag: Some("\"cached-repos-etag\"".to_string()),
        payload: None,
    };
    let fetched = svc
        .fetch_developer_profile_with_cache(
            "someone",
            None,
            user_cache,
            repos_cache,
            Some(&srv.base),
        )
        .await
        .unwrap();
    assert_eq!(fetched.profile.login, "someone");
    // 必须在两个接口上均发送 If-None-Match 请求头（ETag 条件请求路径）。
    let seen = srv.seen_inm.lock().unwrap();
    assert_eq!(
        seen.get("/users/someone").cloned().flatten().as_deref(),
        Some("\"cached-user-etag\"")
    );
    assert_eq!(
        seen.get("/users/someone/repos?sort=updated&per_page=100")
            .cloned()
            .flatten()
            .as_deref(),
        Some("\"cached-repos-etag\"")
    );
    // 200 响应必须返回全新的 ETag 写入记录，供调用方通过 save_etag 进行持久化。
    let etag_of = |suffix: &str| {
        fetched
            .etag_writes
            .iter()
            .find(|w| w.url.ends_with(suffix))
            .map(|w| w.etag.clone())
    };
    assert_eq!(
        etag_of("/users/someone").as_deref(),
        Some("\"user-etag-1\"")
    );
    assert_eq!(
        etag_of("/repos?sort=updated&per_page=100").as_deref(),
        Some("\"repos-etag-1\"")
    );
    assert!(fetched.touched.is_empty());
}

#[tokio::test]
async fn test_profile_fetch_honors_304_from_cache() {
    let mut routes = HashMap::new();
    routes.insert(
        "/users/someone".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: Some("\"user-etag-2\"".to_string()),
            body: user_json("WRONG"),
            honor_inm: Some("\"user-etag-1\"".to_string()),
        },
    );
    routes.insert(
        "/users/someone/repos?sort=updated&per_page=100".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: Some("\"repos-etag-2\"".to_string()),
            body: "[]".to_string(),
            honor_inm: Some("\"repos-etag-1\"".to_string()),
        },
    );
    let srv = spawn_mock(routes).await;
    let svc = test_service();
    let user_cache = CachedEtagPayload {
        etag: Some("\"user-etag-1\"".to_string()),
        payload: Some(user_json("someone")),
    };
    let repos_cache = CachedEtagPayload {
        etag: Some("\"repos-etag-1\"".to_string()),
        payload: Some(repos_json()),
    };
    let fetched = svc
        .fetch_developer_profile_with_cache(
            "someone",
            None,
            user_cache,
            repos_cache,
            Some(&srv.base),
        )
        .await
        .unwrap();
    // 响应 304 时：沿用缓存载荷，无需持久化新的缓存条目，两个端点均需刷新检查时间。
    let profile = &fetched.profile;
    assert_eq!(profile.login, "someone");
    assert!(fetched.etag_writes.is_empty());
    assert_eq!(fetched.touched.len(), 2);
    assert!(profile.repos.iter().any(|r| r.full_name == "someone/r1"));
}

#[tokio::test]
async fn test_profile_marks_repos_truncated_against_public_repos() {
    // 截断标注：public_repos > 实际行数即 repos_truncated=true（单页 100 条
    // 无翻页，前端据此明示截断）；计数一致（或 user 端点缺席归一为行数）不误标。
    let repos_body = repos_json();
    let user = |public_repos: u64| {
        serde_json::json!({
            "login": "someone",
            "name": "someone",
            "html_url": "https://github.com/someone",
            "public_repos": public_repos,
            "followers": 0u64,
            "following": 0u64
        })
        .to_string()
    };

    let mut routes = HashMap::new();
    routes.insert(
        "/users/someone".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: None,
            body: user(5),
            honor_inm: None,
        },
    );
    routes.insert(
        "/users/someone/repos?sort=updated&per_page=100".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: None,
            body: repos_body.clone(),
            honor_inm: None,
        },
    );
    let srv = spawn_mock(routes).await;
    let svc = test_service();
    let profile = svc
        .fetch_developer_profile_with_cache(
            "someone",
            None,
            CachedEtagPayload::default(),
            CachedEtagPayload::default(),
            Some(&srv.base),
        )
        .await
        .unwrap()
        .profile;
    assert_eq!(profile.repos.len(), 1);
    assert!(profile.repos_truncated, "public_repos=5 > 1 行必须标注截断");
    assert_eq!(profile.public_repos, 5);

    let mut routes = HashMap::new();
    routes.insert(
        "/users/someone".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: None,
            body: user(1),
            honor_inm: None,
        },
    );
    routes.insert(
        "/users/someone/repos?sort=updated&per_page=100".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: None,
            body: repos_body,
            honor_inm: None,
        },
    );
    let srv = spawn_mock(routes).await;
    let svc = test_service();
    let profile = svc
        .fetch_developer_profile_with_cache(
            "someone",
            None,
            CachedEtagPayload::default(),
            CachedEtagPayload::default(),
            Some(&srv.base),
        )
        .await
        .unwrap()
        .profile;
    assert!(!profile.repos_truncated, "计数一致不误标");
    assert_eq!(profile.public_repos, 1);
}

#[tokio::test]
async fn test_profile_fetch_rejects_invalid_developer_handles_without_network() {
    let routes = HashMap::new();
    let srv = spawn_mock(routes).await;
    let svc = test_service();
    let over_39 = "a".repeat(40);
    for bad in [
        "",
        "   ",
        "../user/emails",
        "..%2Fuser%2Femails",
        "foo/bar",
        "foo\\bar",
        "..",
        ".",
        "foo?per_page=1#",
        "foo#bar",
        "foo%20bar",
        "foo bar",
        "-foo",
        "foo-",
        "foo--bar",
        over_39.as_str(),
    ] {
        let err = svc
            .fetch_developer_profile_with_cache(
                bad,
                Some("gho_secret_token"),
                CachedEtagPayload::default(),
                CachedEtagPayload::default(),
                Some(&srv.base),
            )
            .await
            .expect_err(&format!("invalid handle {bad:?} must be rejected"));
        assert!(!err.is_empty());
    }
    assert!(
        srv.seen_inm.lock().unwrap().is_empty(),
        "rejected developer handles must never trigger HTTP requests"
    );
    // 合法账号通过校验函数
    for ok in ["a", "foo-bar", "foo123", &"a".repeat(39)] {
        assert_eq!(crate::github::validate_github_username(ok).unwrap(), ok);
    }
}

fn sample_catalog_item(
    id: &str,
    owner: &str,
    repo: &str,
    name: &str,
    verified: bool,
) -> crate::github::models::CatalogItem {
    crate::github::models::CatalogItem {
        release_repo: None,
        id: id.to_string(),
        name: name.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: "https://example.com/icon.png".to_string(),
        icon_bg: "#112233".to_string(),
        description: "中文描述".to_string(),
        description_en: Some("English desc".to_string()),
        category: "dev".to_string(),
        category_name: "开发工具".to_string(),
        aliases: vec![],
        alternatives: vec![],
        default_version: "v1.2.3".to_string(),
        added_at: None,
        released_at: None,
        license: "MIT".to_string(),
        stars: 42,
        forks: 7,
        is_verified: verified,
        homepage: None,
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec!["windows".to_string(), "linux".to_string()],
        identifiers: std::collections::HashMap::new(),
    }
}

#[tokio::test]
async fn test_profile_enriches_catalog_metadata_and_merges_missing_cataloged_items() {
    let mut routes = HashMap::new();
    routes.insert(
        "/users/someone".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: None,
            body: serde_json::json!({
                "login": "someone",
                "name": "Someone",
                "html_url": "https://github.com/someone",
                "public_repos": 5u64,
                "followers": 9u64,
                "following": 1u64
            })
            .to_string(),
            honor_inm: None,
        },
    );
    routes.insert(
        "/users/someone/repos?sort=updated&per_page=100".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: None,
            body: serde_json::json!([
                {
                    "name": "r1",
                    "full_name": "someone/r1",
                    "html_url": "https://github.com/someone/r1",
                    "description": "remote desc",
                    "stargazers_count": 50u64,
                    "forks_count": 3u64,
                    "language": "Rust",
                    "fork": false,
                    "archived": false,
                    "pushed_at": "2026-12-01T10:00:00Z"
                },
                {
                    "name": "forked",
                    "full_name": "someone/forked",
                    "html_url": "https://github.com/someone/forked",
                    "description": "fork desc",
                    "stargazers_count": 1u64,
                    "forks_count": 0u64,
                    "language": "Go",
                    "fork": true,
                    "archived": true,
                    "pushed_at": "2026-11-01T10:00:00Z",
                    "license": { "key": "apache-2.0", "spdx_id": "Apache-2.0" }
                }
            ])
            .to_string(),
            honor_inm: None,
        },
    );
    let srv = spawn_mock(routes).await;

    let remote_item = sample_catalog_item("someone/r1", "someone", "r1", "App R1", true);
    let omitted_local = sample_catalog_item(
        "someone/localapp",
        "someone",
        "localapp",
        "Local App",
        false,
    );
    let svc = crate::github::CatalogService::with_items(vec![remote_item]);
    svc.set_collected_items(vec![omitted_local]);

    let profile = svc
        .fetch_developer_profile_with_cache(
            "someone",
            None,
            CachedEtagPayload::default(),
            CachedEtagPayload::default(),
            Some(&srv.base),
        )
        .await
        .unwrap()
        .profile;

    assert!(!profile.is_offline_fallback);
    // 远端 2 条 < public_repos 5，即使补并本地 1 条后也必须保持截断提示准确。
    assert!(profile.repos_truncated);
    assert_eq!(profile.repos.len(), 3);

    let r1 = profile.repos.iter().find(|r| r.id == "someone/r1").unwrap();
    assert!(r1.in_catalog);
    assert_eq!(r1.name, "App R1");
    assert_eq!(r1.description.as_deref(), Some("中文描述"));
    assert_eq!(r1.description_en.as_deref(), Some("English desc"));
    assert_eq!(r1.icon.as_deref(), Some("https://example.com/icon.png"));
    assert_eq!(r1.icon_bg.as_deref(), Some("#112233"));
    assert_eq!(r1.platforms, vec!["windows", "linux"]);
    assert_eq!(r1.license.as_deref(), Some("MIT"));
    assert!(r1.is_verified);
    assert_eq!(r1.source.as_deref(), Some("remote"));
    assert_eq!(r1.pushed_at.as_deref(), Some("2026-12-01T10:00:00Z"));
    assert!(!r1.is_fork);
    assert!(!r1.is_archived);

    let forked = profile
        .repos
        .iter()
        .find(|r| r.id == "someone/forked")
        .unwrap();
    assert!(!forked.in_catalog);
    assert!(forked.is_fork);
    assert!(forked.is_archived);
    assert_eq!(forked.license.as_deref(), Some("Apache-2.0"));
    assert_eq!(forked.pushed_at.as_deref(), Some("2026-11-01T10:00:00Z"));

    let merged_local = profile
        .repos
        .iter()
        .find(|r| r.id == "someone/localapp")
        .unwrap();
    assert!(merged_local.in_catalog);
    assert!(!merged_local.is_verified);
    assert_eq!(merged_local.source.as_deref(), Some("local"));
    assert_eq!(merged_local.platforms, vec!["windows", "linux"]);
}

#[tokio::test]
async fn test_profile_offline_fallback_does_not_fabricate_followers_or_bio() {
    let srv = spawn_mock(HashMap::new()).await;
    let item = sample_catalog_item("someone/app1", "someone", "app1", "App One", true);
    let svc = crate::github::CatalogService::with_items(vec![item]);

    let profile = svc
        .fetch_developer_profile_with_cache(
            "someone",
            None,
            CachedEtagPayload::default(),
            CachedEtagPayload::default(),
            Some(&srv.base),
        )
        .await
        .unwrap()
        .profile;

    assert!(profile.is_offline_fallback);
    assert_eq!(
        profile.account_type,
        crate::models::GitHubAccountType::Unknown
    );
    assert_eq!(profile.followers, 0);
    assert!(profile.bio.is_none());
    assert!(!profile.repos_truncated);
    assert_eq!(profile.public_repos, 1);
    assert_eq!(profile.repos.len(), 1);
    assert_eq!(profile.repos[0].source.as_deref(), Some("remote"));
}

#[tokio::test]
async fn test_profile_marks_organization_accounts() {
    let mut routes = HashMap::new();
    routes.insert(
        "/users/myorg".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: None,
            body: serde_json::json!({
                "login": "myorg",
                "name": "My Org",
                "html_url": "https://github.com/myorg",
                "type": "Organization",
                "public_repos": 0u64,
                "followers": 12u64,
                "following": 0u64
            })
            .to_string(),
            honor_inm: None,
        },
    );
    let srv = spawn_mock(routes).await;
    let svc = test_service();
    let profile = svc
        .fetch_developer_profile_with_cache(
            "myorg",
            None,
            CachedEtagPayload::default(),
            CachedEtagPayload::default(),
            Some(&srv.base),
        )
        .await
        .unwrap()
        .profile;
    assert_eq!(
        profile.account_type,
        crate::models::GitHubAccountType::Organization
    );
}

#[tokio::test]
async fn test_profile_maps_all_github_account_roles() {
    use crate::models::GitHubAccountType;

    let cases = [
        ("alice", Some("User"), GitHubAccountType::User),
        ("dependabot-bot", Some("Bot"), GitHubAccountType::Bot),
        (
            "migrated-user",
            Some("Mannequin"),
            GitHubAccountType::Mannequin,
        ),
        (
            "corp-ent",
            Some("Enterprise"),
            GitHubAccountType::Enterprise,
        ),
        ("minimal-user", None, GitHubAccountType::User),
        ("mystery", Some("Alien"), GitHubAccountType::Unknown),
    ];

    let mut routes = HashMap::new();
    for (login, raw_type, _) in &cases {
        let mut body = serde_json::json!({
            "login": login,
            "name": login,
            "html_url": format!("https://github.com/{}", login),
            "public_repos": 0u64,
            "followers": 0u64,
            "following": 0u64
        });
        if let Some(t) = raw_type {
            body["type"] = serde_json::json!(t);
        }
        routes.insert(
            format!("/users/{}", login),
            MockResp {
                status: 200,
                reason: "OK",
                etag: None,
                body: body.to_string(),
                honor_inm: None,
            },
        );
    }

    let srv = spawn_mock(routes).await;
    let svc = test_service();
    for (login, _, expected_type) in cases {
        let profile = svc
            .fetch_developer_profile_with_cache(
                login,
                None,
                CachedEtagPayload::default(),
                CachedEtagPayload::default(),
                Some(&srv.base),
            )
            .await
            .unwrap()
            .profile;
        assert_eq!(profile.account_type, expected_type, "login={}", login);
    }
}
