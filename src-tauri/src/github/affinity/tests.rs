use super::super::affinity_text::CatalogIdf;
use super::super::models::CatalogItem;
use super::super::CatalogService;
use super::profile::{
    compute_effective_view_weight, time_decay_with, SHORT_DECAY_HALF_LIFE_DAYS,
};
use super::similarity::{phrase_contains, shared_high_idf_keywords, SIM_CATEGORY_BONUS};
use super::sync::{parse_repo_signals_page, parse_rfc3339_secs, SignalTimeSource};
use crate::db::{Database, FeedbackScope, RawAffinitySignals, RepoRelation, UserRepoSignal};
use std::collections::HashMap;
use super::*;
use crate::github::developer_starred::test_support::{
    spawn_mock, spawn_mock_routes, MockResp, MockRoute,
};
use std::sync::Mutex;

fn sample_catalog() -> Vec<CatalogItem> {
    vec![
        CatalogItem {
            id: "mpv-player/mpv".to_string(),
            name: "mpv".to_string(),
            owner: "mpv-player".to_string(),
            repo: "mpv".to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: "命令行极客视频播放器".to_string(),
            description_en: Some("Command line video player".to_string()),
            category: "media".to_string(),
            category_name: "影音视听".to_string(),
            aliases: vec!["mpv".to_string()],
            alternatives: Vec::new(),
            default_version: "v0.38.0".to_string(),
            added_at: None,
            license: "GPL-2.0".to_string(),
            stars: 28000,
            forks: 2900,
            is_verified: true,
            homepage: None,
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: vec!["windows".to_string()],
            identifiers: HashMap::new(),
        },
        CatalogItem {
            id: "jellyfin/jellyfin-media-player".to_string(),
            name: "Jellyfin Media Player".to_string(),
            owner: "jellyfin".to_string(),
            repo: "jellyfin-media-player".to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: "Jellyfin 官方桌面影音客户端".to_string(),
            description_en: Some("Jellyfin desktop media player".to_string()),
            category: "media".to_string(),
            category_name: "影音视听".to_string(),
            aliases: vec![],
            alternatives: Vec::new(),
            default_version: "v1.11.1".to_string(),
            added_at: None,
            license: "GPL-3.0".to_string(),
            stars: 3500,
            forks: 320,
            is_verified: true,
            homepage: None,
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: vec!["windows".to_string()],
            identifiers: HashMap::new(),
        },
        CatalogItem {
            id: "rustdesk/rustdesk".to_string(),
            name: "RustDesk".to_string(),
            owner: "rustdesk".to_string(),
            repo: "rustdesk".to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: "开源远程桌面软件".to_string(),
            description_en: Some("Open-source remote desktop".to_string()),
            category: "system".to_string(),
            category_name: "系统实用".to_string(),
            aliases: vec![],
            alternatives: Vec::new(),
            default_version: "v1.3.0".to_string(),
            added_at: None,
            license: "AGPL-3.0".to_string(),
            stars: 70000,
            forks: 8000,
            is_verified: true,
            homepage: None,
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: vec!["windows".to_string()],
            identifiers: HashMap::new(),
        },
    ]
}

#[tokio::test]
async fn sync_skips_network_when_github_source_disabled() {
    let db = Database::open_in_memory().unwrap();
    db.set_setting(SETTING_ENABLE_GITHUB_AFFINITY, "false")
        .unwrap();
    let db_mutex = Mutex::new(db);
    // 不可达地址：若真的发请求会得到网络错误而非开关错误
    let res = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "token",
        Some("http://127.0.0.1:9"),
    )
    .await;
    let err = res.expect_err("GitHub 用户信息关闭时应当拒绝同步");
    assert!(err.contains("GitHub 用户信息"), "{err}");
    let db = db_mutex.lock().unwrap();
    assert!(db
        .get_setting(SETTING_AFFINITY_GITHUB_SYNCED_AT)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn sync_github_affinity_signals_sends_etag_and_persists_relations() {
    let starred_json = serde_json::json!([
        {
            "starred_at": "2024-05-01T08:00:00Z",
            "repo": {
                "name": "mpv",
                "full_name": "mpv-player/mpv",
                "description": "Command line video player",
                "stargazers_count": 28000u64,
                "forks_count": 2900u64,
                "language": "C",
                "fork": false
            }
        }
    ])
    .to_string();
    let repos_json = serde_json::json!([
        {
            "name": "rustdesk",
            "full_name": "myuser/rustdesk",
            "description": "Forked remote desktop",
            "stargazers_count": 5u64,
            "forks_count": 1u64,
            "language": "Rust",
            "fork": true
        },
        {
            "name": "my-cli",
            "full_name": "myuser/my-cli",
            "description": "Personal CLI tool",
            "stargazers_count": 20u64,
            "forks_count": 2u64,
            "language": "Rust",
            "fork": false
        }
    ])
    .to_string();

    let mut routes = HashMap::new();
    routes.insert(
        "/user/starred?per_page=100&page=1".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: Some("\"etag-starred-1\"".to_string()),
            body: starred_json,
            honor_inm: Some("\"etag-starred-1\"".to_string()),
        },
    );
    routes.insert(
        "/user/repos?type=owner&sort=updated&per_page=100&page=1".to_string(),
        MockResp {
            status: 200,
            reason: "OK",
            etag: Some("\"etag-repos-1\"".to_string()),
            body: repos_json,
            honor_inm: Some("\"etag-repos-1\"".to_string()),
        },
    );

    let srv = spawn_mock(routes).await;
    let db_mutex = Mutex::new(Database::open_in_memory().unwrap());

    // 首轮同步：200 OK，写入 3 条信号（1 starred, 1 forked, 1 owned）并记录 ETag 与时间戳
    let count = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    assert_eq!(count, 3);

    {
        let db = db_mutex.lock().unwrap();
        let signals = db.get_user_repo_signals().unwrap();
        assert!(signals
            .iter()
            .any(|s| s.full_name == "mpv-player/mpv" && s.relation == "starred"));
        assert!(signals
            .iter()
            .any(|s| s.full_name == "myuser/rustdesk" && s.relation == "forked"));
        assert!(signals
            .iter()
            .any(|s| s.full_name == "myuser/my-cli" && s.relation == "owned"));
        assert!(db
            .get_setting(SETTING_AFFINITY_GITHUB_SYNCED_AT)
            .unwrap()
            .is_some());
    }

    // 第二轮同步：携带 If-None-Match 命中 304 Not Modified，不报错且保留 3 条信号
    let count2 = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    assert_eq!(count2, 3);
    let seen = srv.seen_inm.lock().unwrap();
    assert_eq!(
        seen.get("/user/starred?per_page=100&page=1")
            .cloned()
            .flatten()
            .as_deref(),
        Some("\"etag-starred-1\"")
    );
    assert_eq!(
        seen.get("/user/repos?type=owner&sort=updated&per_page=100&page=1")
            .cloned()
            .flatten()
            .as_deref(),
        Some("\"etag-repos-1\"")
    );
}

fn mk_repo_json(items: Vec<(String, bool, &str)>) -> String {
    let arr: Vec<serde_json::Value> = items
        .into_iter()
        .map(|(full_name, fork, lang)| {
            let name = full_name.split('/').nth(1).unwrap_or("repo");
            serde_json::json!({
                "name": name,
                "full_name": full_name,
                "description": format!("desc {name}"),
                "stargazers_count": 42u64,
                "forks_count": 5u64,
                "language": lang,
                "fork": fork
            })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

/// `star+json` 包装格式的 Star 页（`starred_at` 按序号递减）。
fn mk_starred_json(items: Vec<(String, bool, &str)>) -> String {
    let bare: Vec<serde_json::Value> = serde_json::from_str(&mk_repo_json(items)).unwrap();
    let arr: Vec<serde_json::Value> = bare
        .into_iter()
        .enumerate()
        .map(|(i, repo)| {
            let ts = 1_700_000_000i64 - (i as i64) * 60;
            let starred_at = time::OffsetDateTime::from_unix_timestamp(ts)
                .unwrap()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap();
            serde_json::json!({ "starred_at": starred_at, "repo": repo })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

#[tokio::test]
async fn sync_github_affinity_signals_paginates_all_pages_and_recovers_on_304() {
    let starred_p1: Vec<(String, bool, &str)> = (0..100)
        .map(|i| (format!("org/starred-{i}"), false, "Rust"))
        .collect();
    let starred_p2: Vec<(String, bool, &str)> = (100..135)
        .map(|i| (format!("org/starred-{i}"), false, "TypeScript"))
        .collect();
    let repos_p1: Vec<(String, bool, &str)> = (0..100)
        .map(|i| (format!("me/repo-{i}"), i % 2 == 0, "Rust"))
        .collect();
    let repos_p2: Vec<(String, bool, &str)> = (100..112)
        .map(|i| (format!("me/repo-{i}"), true, "Go"))
        .collect();

    let mut routes = HashMap::new();
    routes.insert(
        "/user/starred?per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"s-etag-1\"".to_string()),
                body: mk_starred_json(starred_p1),
                honor_inm: Some("\"s-etag-1\"".to_string()),
            },
            link: Some(
                "<https://api.github.com/user/starred?per_page=100&page=2>; rel=\"next\""
                    .to_string(),
            ),
        },
    );
    routes.insert(
        "/user/starred?per_page=100&page=2".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"s-etag-2\"".to_string()),
                body: mk_starred_json(starred_p2),
                honor_inm: Some("\"s-etag-2\"".to_string()),
            },
            link: None,
        },
    );
    routes.insert(
        "/user/repos?type=owner&sort=updated&per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"r-etag-1\"".to_string()),
                body: mk_repo_json(repos_p1),
                honor_inm: Some("\"r-etag-1\"".to_string()),
            },
            link: Some(
                "<https://api.github.com/user/repos?type=owner&sort=updated&per_page=100&page=2>; rel=\"next\""
                    .to_string(),
            ),
        },
    );
    routes.insert(
        "/user/repos?type=owner&sort=updated&per_page=100&page=2".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"r-etag-2\"".to_string()),
                body: mk_repo_json(repos_p2),
                honor_inm: Some("\"r-etag-2\"".to_string()),
            },
            link: None,
        },
    );

    let srv = spawn_mock_routes(routes).await;
    let db_mutex = Mutex::new(Database::open_in_memory().unwrap());

    let total = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    // 135 starred + 112 owner repos = 247
    assert_eq!(total, 247);

    {
        let db = db_mutex.lock().unwrap();
        let signals = db.get_user_repo_signals().unwrap();
        let starred_cnt = signals.iter().filter(|s| s.relation == "starred").count();
        let forked_cnt = signals.iter().filter(|s| s.relation == "forked").count();
        let owned_cnt = signals.iter().filter(|s| s.relation == "owned").count();
        assert_eq!(starred_cnt, 135, "必须突破单页 100 上限拉全全部 Star");
        assert_eq!(forked_cnt, 62);
        assert_eq!(owned_cnt, 50);
        assert!(signals.iter().any(|s| s.full_name == "org/starred-134"));
        assert!(signals.iter().any(|s| s.full_name == "me/repo-111"));
    }

    // 清空 GitHub 账号信号后再次同步：两页均命中 304，必须完整从 api_etag_cache 恢复全部 247 条
    db_mutex
        .lock()
        .unwrap()
        .clear_github_account_signals()
        .unwrap();
    let restored = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    assert_eq!(restored, 247);

    let seen = srv.seen_inm.lock().unwrap();
    assert_eq!(
        seen.get("/user/starred?per_page=100&page=2")
            .cloned()
            .flatten()
            .as_deref(),
        Some("\"s-etag-2\"")
    );
    assert_eq!(
        seen.get("/user/repos?type=owner&sort=updated&per_page=100&page=2")
            .cloned()
            .flatten()
            .as_deref(),
        Some("\"r-etag-2\"")
    );
}

#[tokio::test]
async fn sync_github_affinity_signals_preserves_existing_on_partial_page_failure() {
    let starred_p1: Vec<(String, bool, &str)> = (0..100)
        .map(|i| (format!("org/starred-{i}"), false, "Rust"))
        .collect();

    let mut routes = HashMap::new();
    routes.insert(
        "/user/starred?per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"s-etag-1\"".to_string()),
                body: mk_starred_json(starred_p1),
                honor_inm: None,
            },
            link: Some(
                "<https://api.github.com/user/starred?per_page=100&page=2>; rel=\"next\""
                    .to_string(),
            ),
        },
    );
    // page=2 缺失 → mock 返回 404 Failed
    routes.insert(
        "/user/repos?type=owner&sort=updated&per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"r-etag-1\"".to_string()),
                body: mk_repo_json(vec![("me/tool".to_string(), false, "Rust")]),
                honor_inm: None,
            },
            link: None,
        },
    );

    let srv = spawn_mock_routes(routes).await;
    let db_mutex = Mutex::new(Database::open_in_memory().unwrap());
    // 预置既有 starred 信号
    db_mutex
        .lock()
        .unwrap()
        .upsert_user_repo_signals(&[UserRepoSignal {
            full_name: "keep/existing".to_string(),
            relation: "starred".to_string(),
            language: "Rust".to_string(),
            description: "keep".to_string(),
            stars: 10,
            forks: 1,
            updated_at: 1_700_000_000,
        }])
        .unwrap();

    let total = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    // repos 成功（1 owned），starred 因第 2 页失败而保留既有 keep/existing
    assert_eq!(total, 2);
    let db = db_mutex.lock().unwrap();
    let signals = db.get_user_repo_signals().unwrap();
    assert!(signals
        .iter()
        .any(|s| s.full_name == "keep/existing" && s.relation == "starred"));
    assert!(!signals.iter().any(|s| s.full_name == "org/starred-0"));
    assert!(db
        .get_setting(SETTING_AFFINITY_GITHUB_SYNCED_AT)
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn sync_github_affinity_signals_prunes_stale_trailing_page_etag_when_shrinking() {
    let db_mutex = Mutex::new(Database::open_in_memory().unwrap());
    {
        let db = db_mutex.lock().unwrap();
        // 模拟历史曾同步过第 2 页缓存
        db.save_etag(
            &CatalogService::affinity_starred_page_endpoint(2),
            "\"old-p2\"",
            "[]",
            1_700_000_000,
        )
        .unwrap();
    }

    let mut routes = HashMap::new();
    routes.insert(
        "/user/starred?per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"s-only-p1\"".to_string()),
                body: mk_starred_json(vec![("org/one".to_string(), false, "Rust")]),
                honor_inm: Some("\"s-only-p1\"".to_string()),
            },
            link: None,
        },
    );
    routes.insert(
        "/user/repos?type=owner&sort=updated&per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"r-only-p1\"".to_string()),
                body: mk_repo_json(vec![]),
                honor_inm: Some("\"r-only-p1\"".to_string()),
            },
            link: None,
        },
    );

    let srv = spawn_mock_routes(routes).await;
    let count = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    assert_eq!(count, 1);

    {
        let db = db_mutex.lock().unwrap();
        assert!(db
            .get_etag(&CatalogService::affinity_starred_page_endpoint(2))
            .unwrap()
            .is_none());
    }

    // 二次同步（page=1 返回 304）不应再去探已被清理的 page=2
    let count2 = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    assert_eq!(count2, 1);
    let counts = srv.request_counts.lock().unwrap();
    assert_eq!(
        counts.get("/user/starred?per_page=100&page=1").copied(),
        Some(2)
    );
    assert_eq!(
        counts.get("/user/starred?per_page=100&page=2").copied(),
        None
    );
}

#[tokio::test]
async fn sync_github_affinity_signals_recovers_when_trailing_page_etag_evicted_and_touches_304_lru(
) {
    let starred_p1: Vec<(String, bool, &str)> = (0..100)
        .map(|i| (format!("org/starred-{i}"), false, "Rust"))
        .collect();
    let starred_p2: Vec<(String, bool, &str)> = (100..135)
        .map(|i| (format!("org/starred-{i}"), false, "TypeScript"))
        .collect();

    let mut routes = HashMap::new();
    routes.insert(
        "/user/starred?per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"s-etag-1\"".to_string()),
                body: mk_starred_json(starred_p1),
                honor_inm: Some("\"s-etag-1\"".to_string()),
            },
            link: Some(
                "<https://api.github.com/user/starred?per_page=100&page=2>; rel=\"next\""
                    .to_string(),
            ),
        },
    );
    routes.insert(
        "/user/starred?per_page=100&page=2".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"s-etag-2\"".to_string()),
                body: mk_starred_json(starred_p2),
                honor_inm: Some("\"s-etag-2\"".to_string()),
            },
            link: None,
        },
    );
    routes.insert(
        "/user/repos?type=owner&sort=updated&per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"r-etag-1\"".to_string()),
                body: mk_repo_json(vec![]),
                honor_inm: Some("\"r-etag-1\"".to_string()),
            },
            link: None,
        },
    );

    let srv = spawn_mock_routes(routes).await;
    let db_mutex = Mutex::new(Database::open_in_memory().unwrap());

    let count1 = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    assert_eq!(count1, 135);

    // 模拟 page=2 缓存被 LRU 淘汰且 page=1 时间戳老化；304 响应不带 Link 头时仍必须续拉 page=2 恢复全量 135 条
    {
        let db = db_mutex.lock().unwrap();
        db.touch_etag(&CatalogService::affinity_starred_page_endpoint(1), 100)
            .unwrap();
        db.delete_etag(&CatalogService::affinity_starred_page_endpoint(2))
            .unwrap();
        db.save_etag(
            "https://api.github.com/repos/other/older",
            "\"old\"",
            "{}",
            500,
        )
        .unwrap();
    }

    let count2 = CatalogService::sync_github_affinity_signals_bg(
        &db_mutex,
        "gho_test_token",
        Some(&srv.base),
    )
    .await
    .unwrap();
    assert_eq!(count2, 135);

    {
        let db = db_mutex.lock().unwrap();
        let signals = db.get_user_repo_signals().unwrap();
        assert_eq!(
            signals.len(),
            135,
            "尾页缓存缺失时不得在 page=1 (304) 处截断"
        );
        // page=1 与 repos?page=1 命中 304 后均刷新了 last_checked_at，保留最近 3 条时只淘汰 older 行
        db.prune_api_etag_cache(3).unwrap();
        assert!(db
            .get_etag(&CatalogService::affinity_starred_page_endpoint(1))
            .unwrap()
            .is_some());
        assert!(db
            .get_etag(&CatalogService::affinity_starred_page_endpoint(2))
            .unwrap()
            .is_some());
        assert!(db
            .get_etag("https://api.github.com/repos/other/older")
            .unwrap()
            .is_none());
    }
}

fn single_page_routes(starred_body: String, repos_body: String) -> HashMap<String, MockRoute> {
    let mut routes = HashMap::new();
    routes.insert(
        "/user/starred?per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"s-new\"".to_string()),
                body: starred_body,
                honor_inm: Some("\"s-new\"".to_string()),
            },
            link: None,
        },
    );
    routes.insert(
        "/user/repos?type=owner&sort=updated&per_page=100&page=1".to_string(),
        MockRoute {
            resp: MockResp {
                status: 200,
                reason: "OK",
                etag: Some("\"r-new\"".to_string()),
                body: repos_body,
                honor_inm: Some("\"r-new\"".to_string()),
            },
            link: None,
        },
    );
    routes
}

#[tokio::test]
async fn starred_sync_uses_star_json_and_real_timestamps() {
    let starred = serde_json::json!([
        { "starred_at": "2024-05-01T08:00:00Z",
          "repo": { "full_name": "org/new-star", "language": "Rust" } },
        { "starred_at": "2019-01-02T03:04:05Z",
          "repo": { "full_name": "org/old-star", "language": "C" } }
    ])
    .to_string();
    let repos = serde_json::json!([
        { "full_name": "me/pushed", "fork": false,
          "pushed_at": "2023-03-04T05:06:07Z", "updated_at": "2020-01-01T00:00:00Z" },
        { "full_name": "me/updated-only", "fork": true,
          "updated_at": "2021-06-07T08:09:10Z" }
    ])
    .to_string();
    let srv = spawn_mock_routes(single_page_routes(starred, repos)).await;
    let db_mutex = Mutex::new(Database::open_in_memory().unwrap());
    CatalogService::sync_github_affinity_signals_bg(&db_mutex, "t", Some(&srv.base))
        .await
        .unwrap();

    let ts = |s: &str| parse_rfc3339_secs(Some(s)).unwrap();
    let db = db_mutex.lock().unwrap();
    let sigs = db.get_user_repo_signals().unwrap();
    let at = |name: &str| {
        sigs.iter()
            .find(|s| s.full_name == name)
            .unwrap()
            .updated_at
    };
    assert_eq!(at("org/new-star"), ts("2024-05-01T08:00:00Z"));
    assert_eq!(at("org/old-star"), ts("2019-01-02T03:04:05Z"));
    assert_eq!(at("me/pushed"), ts("2023-03-04T05:06:07Z"));
    assert_eq!(at("me/updated-only"), ts("2021-06-07T08:09:10Z"));

    let accepts = srv.seen_accept.lock().unwrap();
    assert_eq!(
        accepts
            .get("/user/starred?per_page=100&page=1")
            .cloned()
            .flatten()
            .as_deref(),
        Some(STARRED_ACCEPT)
    );
}

#[test]
fn bare_starred_page_falls_back_to_decreasing_index_timestamps() {
    let now = 1_700_000_000i64;
    let body = mk_repo_json(vec![
        ("org/first".to_string(), false, "Rust"),
        ("org/second".to_string(), false, "Rust"),
    ]);
    let page = parse_repo_signals_page(&body, now, 100, SignalTimeSource::StarredAt, &|_| {
        RepoRelation::Starred
    })
    .unwrap();
    assert_eq!(page.raw_count, 2);
    let sig = &page.signals;
    assert!(sig[0].updated_at > sig[1].updated_at);
    assert_eq!(sig[0].updated_at, now - 100 * 3600);
    assert_eq!(sig[1].updated_at, now - 101 * 3600);
}

#[tokio::test]
async fn legacy_starred_cache_skips_if_none_match_and_upgrades() {
    let db_mutex = Mutex::new(Database::open_in_memory().unwrap());
    let ep = CatalogService::affinity_starred_page_endpoint(1);
    db_mutex
        .lock()
        .unwrap()
        .save_etag(
            &ep,
            "\"s-new\"",
            &mk_repo_json(vec![("org/old".to_string(), false, "Rust")]),
            1_700_000_000,
        )
        .unwrap();

    let srv = spawn_mock_routes(single_page_routes(
        mk_starred_json(vec![("org/old".to_string(), false, "Rust")]),
        mk_repo_json(vec![]),
    ))
    .await;
    CatalogService::sync_github_affinity_signals_bg(&db_mutex, "t", Some(&srv.base))
        .await
        .unwrap();

    let seen = srv.seen_inm.lock().unwrap();
    assert_eq!(
        seen.get("/user/starred?per_page=100&page=1")
            .cloned()
            .flatten(),
        None,
        "旧格式缓存不得携带 If-None-Match"
    );
    let db = db_mutex.lock().unwrap();
    let payload = db.get_cached_payload(&ep).unwrap().unwrap();
    assert!(payload.contains("\"starred_at\""));
    let sigs = db.get_user_repo_signals().unwrap();
    assert_eq!(sigs[0].updated_at, 1_700_000_000);
}

#[tokio::test]
async fn legacy_upgrade_happens_once_even_if_server_keeps_bare_format() {
    let db_mutex = Mutex::new(Database::open_in_memory().unwrap());
    let ep = CatalogService::affinity_starred_page_endpoint(1);
    let bare = mk_repo_json(vec![("org/old".to_string(), false, "Rust")]);
    db_mutex
        .lock()
        .unwrap()
        .save_etag(&ep, "\"s-new\"", &bare, 1_700_000_000)
        .unwrap();
    let srv = spawn_mock_routes(single_page_routes(bare, mk_repo_json(vec![]))).await;
    let path = "/user/starred?per_page=100&page=1";

    CatalogService::sync_github_affinity_signals_bg(&db_mutex, "t", Some(&srv.base))
        .await
        .unwrap();
    assert_eq!(
        srv.seen_inm.lock().unwrap().get(path).cloned().flatten(),
        None
    );

    CatalogService::sync_github_affinity_signals_bg(&db_mutex, "t", Some(&srv.base))
        .await
        .unwrap();
    assert_eq!(
        srv.seen_inm
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .flatten()
            .as_deref(),
        Some("\"s-new\""),
        "升级过一次后应恢复条件请求"
    );
}

#[test]
fn cooldown_check_triggers_after_six_hours_or_fifteen_days() {
    let now = 1_700_000_000i64;
    assert!(should_sync_affinity_on_startup(None, now));
    // 15 天前同步过 → 必须触发跨周期保鲜同步
    let fifteen_days_ago = now - 15 * 86400;
    assert!(should_sync_affinity_on_startup(Some(fifteen_days_ago), now));
    // 1 小时前同步过 → 冷却期内不重复触发
    let one_hour_ago = now - 3600;
    assert!(!should_sync_affinity_on_startup(Some(one_hour_ago), now));
}

#[test]
fn profile_boosts_matching_category_and_penalizes_already_known_seed() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        repo_signals: vec![UserRepoSignal {
            full_name: "someone/ffmpeg-gui".to_string(),
            relation: "starred".to_string(),
            language: "C++".to_string(),
            description: "Video and audio stream player with ffmpeg".to_string(),
            stars: 5000,
            forks: 600,
            updated_at: now - 3600,
        }],
        user_stars: vec![],
        favorites: vec![("mpv-player/mpv".to_string(), now - 1800)],
        watched: vec![],
        ..Default::default()
    };

    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!(profile.has_signals);
    assert!(
        profile
            .category_weights
            .get("media")
            .copied()
            .unwrap_or(0.0)
            > 0.7,
        "media 分类权重应当显著高于其他分类"
    );

    let mpv_summary = catalog[0].to_summary();
    let jellyfin_summary = catalog[1].to_summary();
    let rustdesk_summary = catalog[2].to_summary();

    let boost_jellyfin = profile.affinity_boost(&jellyfin_summary);
    let boost_mpv = profile.affinity_boost(&mpv_summary);
    let boost_rustdesk = profile.affinity_boost(&rustdesk_summary);

    assert!(
        boost_jellyfin > boost_rustdesk + 2.0,
        "同属 media 分类且未被收藏的 Jellyfin 应获得比 system 分类更高的画像增益"
    );
    assert!(
        boost_jellyfin > boost_mpv,
        "已收藏的种子应用 mpv 自身施加适度让位降权，优先推新同分类未收藏应用 Jellyfin"
    );
}

#[test]
fn signal_sources_gate_local_and_github_contributions() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        repo_signals: vec![UserRepoSignal {
            full_name: "rustdesk/rustdesk".to_string(),
            relation: "starred".to_string(),
            language: "Rust".to_string(),
            description: "Remote desktop".to_string(),
            stars: 70000,
            forks: 8000,
            updated_at: now,
        }],
        favorites: vec![("mpv-player/mpv".to_string(), now)],
        installed: vec![("jellyfin/jellyfin-media-player".to_string(), now)],
        ..Default::default()
    };
    let only = |local, github| {
        UserAffinityProfile::from_signals_with_sources(
            &raw,
            &catalog,
            now,
            AffinitySources { local, github },
        )
    };

    let github_only = only(false, true);
    assert!(github_only.category_weights.contains_key("system"));
    assert!(!github_only.category_weights.contains_key("media"));
    assert!(!github_only.known_ids.contains("mpv-player/mpv"));
    // 已安装集合不受开关影响：精选页仍需排除已装应用
    assert!(github_only
        .installed_ids
        .contains("jellyfin/jellyfin-media-player"));

    let local_only = only(true, false);
    assert!(local_only.category_weights.contains_key("media"));
    assert!(!local_only.category_weights.contains_key("system"));
    assert!(!local_only.known_ids.contains("rustdesk/rustdesk"));

    let none = only(false, false);
    assert!(!none.has_signals);
    assert!(none
        .installed_ids
        .contains("jellyfin/jellyfin-media-player"));

    // 只开 GitHub 且尚无 GitHub 数据：冷启动选择卡填的兴趣方向仍让画像脱离冷启动
    let seeds_only = RawAffinitySignals {
        interest_seeds: vec!["games".to_string()],
        ..Default::default()
    };
    let github_cold = UserAffinityProfile::from_signals_with_sources(
        &seeds_only,
        &catalog,
        now,
        AffinitySources {
            local: false,
            github: true,
        },
    );
    assert!(github_cold.has_signals);
    assert!(github_cold.category_weights.contains_key("games"));
}

#[test]
fn forked_repo_matches_upstream_catalog_item_by_repo_name() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        repo_signals: vec![UserRepoSignal {
            full_name: "myuser/rustdesk".to_string(),
            relation: "forked".to_string(),
            language: "Rust".to_string(),
            description: String::new(),
            stars: 1,
            forks: 0,
            updated_at: now,
        }],
        ..Default::default()
    };

    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!(profile.has_signals);
    assert!(
        profile
            .category_weights
            .get("system")
            .copied()
            .unwrap_or(0.0)
            > 0.8,
        "Fork 的 myuser/rustdesk 应当反查命中上游 rustdesk/rustdesk 并赋予 system 分类权重"
    );
}

#[test]
fn installed_signal_alone_builds_profile_and_marks_known() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        installed: vec![("rustdesk/rustdesk".to_string(), now - 60)],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!(profile.has_signals);
    assert!(
        profile
            .category_weights
            .get("system")
            .copied()
            .unwrap_or(0.0)
            > 0.0
    );
    assert!(profile.known_ids.contains("rustdesk/rustdesk"));
    assert!(profile.installed_ids.contains("rustdesk/rustdesk"));
    assert_eq!(profile.signal_count, 1);
    assert_eq!(profile.seeds[0].relation, SeedRelation::Installed);
}

#[test]
fn short_decay_halves_after_seven_days() {
    let now = 1_700_000_000i64;
    let d = time_decay_with(now - 7 * 86400, now, SHORT_DECAY_HALF_LIFE_DAYS, 0.0);
    assert!(
        (d - 0.5).abs() < 0.005,
        "7 天前的浏览权重应约为一半，实际 {d}"
    );
}

#[test]
fn search_queries_only_touch_token_weights() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        searches: vec![("remote desktop".to_string(), now)],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!(profile.category_weights.is_empty());
    assert!(profile.token_weights.contains_key("remote"));
    assert!(
        !profile.token_weights.contains_key("desktop"),
        "desktop 是停用词"
    );
}

#[test]
fn interest_seeds_count_as_signals_and_category_feedback_halves_weight() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let mut raw = RawAffinitySignals {
        interest_seeds: vec!["media".to_string(), "system".to_string()],
        ..Default::default()
    };
    let base = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!(base.has_signals);
    assert_eq!(base.signal_count, 2);
    let before = base.category_weights["media"];

    raw.feedback = vec![crate::db::FeedFeedback {
        target: "media".to_string(),
        scope: FeedbackScope::Category,
        created_at: now,
    }];
    let after = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!((after.category_weights["media"] - before * 0.5).abs() < 1e-9);
}

#[test]
fn app_feedback_is_exposed_even_without_signals() {
    let catalog = sample_catalog();
    let raw = RawAffinitySignals {
        feedback: vec![crate::db::FeedFeedback {
            target: "mpv-player/mpv".to_string(),
            scope: FeedbackScope::App,
            created_at: 1,
        }],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, 10);
    assert!(!profile.has_signals);
    assert!(profile.dismissed_app_ids.contains("mpv-player/mpv"));
}

#[test]
fn explain_matches_boost_sources_and_orders_category_first() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        favorites: vec![("mpv-player/mpv".to_string(), now)],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    let jellyfin = catalog[1].to_summary();
    let reasons = profile.affinity_explain(&jellyfin);
    assert!(!reasons.is_empty());
    assert_eq!(
        reasons[0],
        Reason::Category {
            category: "media".to_string()
        }
    );
    // 已知条目自身不出作者理由
    let mpv = catalog[0].to_summary();
    assert!(!profile
        .affinity_explain(&mpv)
        .iter()
        .any(|r| matches!(r, Reason::Owner { .. })));
    assert!(reasons.len() <= MAX_REASONS);
}

#[test]
fn top_seeds_have_distinct_categories() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        favorites: vec![
            ("mpv-player/mpv".to_string(), now),
            ("jellyfin/jellyfin-media-player".to_string(), now),
            ("rustdesk/rustdesk".to_string(), now),
        ],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    let seeds = profile.top_seeds(5);
    assert_eq!(seeds.len(), 2);
    assert_ne!(seeds[0].category, seeds[1].category);
}

#[test]
fn seed_similarity_needs_keyword_evidence_category_and_owner_only_add() {
    let mut catalog = filler(30);
    catalog.push(cat_item(
        "acme/player",
        "media",
        "video player",
        &["播放器", "video player"],
    ));
    catalog.push(cat_item(
        "other/player",
        "media",
        "video player",
        &["播放器"],
    ));
    catalog.push(cat_item("third/player", "dev", "video player", &["播放器"]));
    catalog.push(cat_item(
        "acme/editor",
        "media",
        "markdown notes",
        &["笔记"],
    ));
    let aliases: HashMap<String, Vec<String>> = catalog
        .iter()
        .map(|c| (c.id.to_lowercase(), c.aliases.clone()))
        .collect();
    let idf = CatalogIdf::from_catalog(&catalog);
    let sim = |a: usize, b: usize| {
        seed_similarity_with_idf(
            &catalog[a].to_summary(),
            &catalog[b].to_summary(),
            Some(&idf),
            Some(&aliases),
        )
    };
    let (seed, same_cat, cross_cat, same_owner_unrelated) = (30, 31, 32, 33);
    // 同分类 + 同作者但没有共享关键词：不相似
    assert_eq!(sim(seed, same_owner_unrelated), 0.0);
    // 关键词成立后，同分类只是加分，跨分类同样能成立
    let cross = sim(seed, cross_cat);
    let same = sim(seed, same_cat);
    assert!(cross >= 0.28, "cross = {cross}");
    assert!(
        (same - cross - SIM_CATEGORY_BONUS).abs() < 1e-9,
        "{same} {cross}"
    );
}

#[test]
fn phrase_containment_respects_word_boundaries() {
    assert!(phrase_contains("vim编辑器", "编辑器"));
    assert!(phrase_contains("code editor", "editor"));
    assert!(phrase_contains("rust编辑器", "rust"));
    assert!(!phrase_contains("google", "go"));
    assert!(!phrase_contains("mpv", "m"));
}

#[test]
fn shared_keywords_show_phrases_and_stitch_cjk_bigrams() {
    let seed = cat_item("a/agent", "dev", "开源编程智能体", &["coding agent"]).to_summary();
    let cand = cat_item("b/agent", "dev", "终端里的编程智能体", &["coding agent"]).to_summary();
    let aliases: HashMap<String, Vec<String>> = [
        ("a/agent".to_string(), vec!["coding agent".to_string()]),
        ("b/agent".to_string(), vec!["coding agent".to_string()]),
    ]
    .into_iter()
    .collect();
    let kw = shared_high_idf_keywords(
        &similarity_tokens(&seed, Some(&aliases)),
        &similarity_tokens(&cand, Some(&aliases)),
        &CatalogIdf::default(),
    );
    assert_eq!(
        kw.first().map(String::as_str),
        Some("coding agent"),
        "{kw:?}"
    );
    assert!(kw.iter().any(|k| k == "编程智能体"), "{kw:?}");
    // 被短语覆盖的词元与双字碎片不单独出现
    assert!(!kw.iter().any(|k| k == "coding" || k == "程智"), "{kw:?}");
}

/// 别名先产出某个双字词元时，全文去重会让它从简介的词元序列里消失；
/// 拼词按双字链进行，不受去重影响，也不把被长词包含的片段单列。
#[test]
fn cjk_stitching_survives_bigram_dedup_across_aliases() {
    let seed = cat_item("a/agent", "dev", "开源编程智能体", &[]).to_summary();
    let cand = cat_item("b/agent", "dev", "编程智能体", &["智能助手"]).to_summary();
    let aliases: HashMap<String, Vec<String>> =
        [("b/agent".to_string(), vec!["智能助手".to_string()])]
            .into_iter()
            .collect();
    let kw = shared_high_idf_keywords(
        &similarity_tokens(&seed, Some(&aliases)),
        &similarity_tokens(&cand, Some(&aliases)),
        &CatalogIdf::default(),
    );
    assert!(kw.iter().any(|k| k == "编程智能体"), "{kw:?}");
    assert!(
        !kw.iter()
            .any(|k| k == "智能" || k == "编程智" || k == "能体" || k == "程智"),
        "{kw:?}"
    );
}

/// 短语覆盖按词边界判断：短语 `google drive` 不覆盖共享词元 `go`。
#[test]
fn phrase_coverage_respects_word_boundaries() {
    let seed =
        cat_item("a/sync", "tools", "sync written in go", &["google drive"]).to_summary();
    let cand = cat_item("b/sync", "tools", "go sync client", &["google drive"]).to_summary();
    let aliases: HashMap<String, Vec<String>> = [
        ("a/sync".to_string(), vec!["google drive".to_string()]),
        ("b/sync".to_string(), vec!["google drive".to_string()]),
    ]
    .into_iter()
    .collect();
    let kw = shared_high_idf_keywords(
        &similarity_tokens(&seed, Some(&aliases)),
        &similarity_tokens(&cand, Some(&aliases)),
        &CatalogIdf::default(),
    );
    assert_eq!(
        kw.first().map(String::as_str),
        Some("google drive"),
        "{kw:?}"
    );
    assert!(kw.iter().any(|k| k == "go"), "{kw:?}");
    assert!(!kw.iter().any(|k| k == "google" || k == "drive"), "{kw:?}");
}

fn cat_item(id: &str, category: &str, desc: &str, aliases: &[&str]) -> CatalogItem {
    let (owner, repo) = id.split_once('/').unwrap();
    CatalogItem {
        id: id.to_string(),
        name: repo.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: desc.to_string(),
        description_en: None,
        category: category.to_string(),
        category_name: category.to_string(),
        aliases: aliases.iter().map(|a| a.to_string()).collect(),
        alternatives: Vec::new(),
        default_version: "v1".to_string(),
        added_at: None,
        license: "MIT".to_string(),
        stars: 1000,
        forks: 100,
        is_verified: true,
        homepage: None,
        install_dirs: vec![],
        search_subdirs: vec![],
        publishers: vec![],
        platforms: vec!["windows".to_string()],
        identifiers: HashMap::new(),
    }
}

/// 目录填充：让 IDF 接近真实目录量级。
fn filler(n: usize) -> Vec<CatalogItem> {
    (0..n)
        .map(|i| cat_item(&format!("filler{i}/thing{i}"), "dev", "generic helper", &[]))
        .collect()
}

#[test]
fn keyword_score_is_monotonic_in_matched_set() {
    let mut catalog = filler(20);
    catalog.push(cat_item("seed/fav", "media", "ffmpeg video player", &[]));
    catalog.push(cat_item("studio/a", "media", "video", &[]));
    catalog.push(cat_item("studio/b", "media", "video player ffmpeg", &[]));
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        favorites: vec![("seed/fav".to_string(), now)],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    let a = catalog[21].to_summary();
    let b = catalog[22].to_summary();
    assert!(
        profile.affinity_boost(&b) > profile.affinity_boost(&a),
        "命中更多偏好词的候选得分必须更高"
    );
}

#[test]
fn local_favorites_survive_flood_of_github_repos() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let descs = [
        "A library for parsing data",
        "Command line helper for developers",
        "Async runtime and framework",
        "Personal dotfiles",
    ];
    let repo_signals: Vec<UserRepoSignal> = (0..300)
        .map(|i| UserRepoSignal {
            full_name: format!("org{i}/repo{i}"),
            relation: "starred".to_string(),
            language: if i % 2 == 0 { "Rust" } else { "Python" }.to_string(),
            description: descs[i % descs.len()].to_string(),
            stars: 5000,
            forks: 300,
            updated_at: now - (i as i64) * 3600,
        })
        .collect();
    let raw = RawAffinitySignals {
        repo_signals,
        favorites: vec![
            ("mpv-player/mpv".to_string(), now),
            ("jellyfin/jellyfin-media-player".to_string(), now),
        ],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!(
        profile.category_weights["media"] >= 0.45,
        "{:?}",
        profile.category_weights
    );
    let top: Vec<String> = profile
        .top_categories(2)
        .into_iter()
        .map(|(c, _)| c)
        .collect();
    assert!(top.contains(&"media".to_string()), "{top:?}");
}

#[test]
fn chinese_search_history_yields_keyword_boost_and_reason() {
    let mut catalog = sample_catalog();
    catalog.extend(filler(20));
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        searches: vec![("远程桌面".to_string(), now)],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!(profile.has_signals);
    let rustdesk = catalog[2].to_summary();
    assert!(profile.affinity_boost(&rustdesk) > 0.0);
    assert!(profile
        .affinity_explain(&rustdesk)
        .iter()
        .any(|r| matches!(r, Reason::Keywords { .. })));
    assert_eq!(profile.affinity_boost(&catalog[0].to_summary()), 0.0);
}

#[test]
fn uncataloged_local_signals_use_briefs_or_repo_name() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let mut briefs = HashMap::new();
    briefs.insert(
        "acme/player".to_string(),
        crate::db::UncatalogedSignalBrief {
            name: "Player".to_string(),
            owner: "acme".to_string(),
            repo: "player".to_string(),
            description: String::new(),
            description_en: Some("A tiny video player".to_string()),
            category: "external".to_string(),
        },
    );
    let raw = RawAffinitySignals {
        favorites: vec![("acme/player".to_string(), now)],
        views: vec![("other/markdown-notes".to_string(), now)],
        uncataloged_briefs: briefs,
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert!(profile.has_signals);
    assert_eq!(profile.signal_count, 2);
    assert!(profile.category_weights.contains_key("media"));
    assert!(profile.category_weights.contains_key("office"));
    assert!(profile.owner_weights.contains_key("acme"));
    assert!(profile.explicit_local_ids.contains("acme/player"));
}

#[test]
fn explicit_local_ids_ignore_local_source_switch() {
    let catalog = sample_catalog();
    let raw = RawAffinitySignals {
        favorites: vec![("mpv-player/mpv".to_string(), 1)],
        watched: vec![("rustdesk/rustdesk".to_string(), 1)],
        installed: vec![("jellyfin/jellyfin-media-player".to_string(), 1)],
        feedback: vec![crate::db::FeedFeedback {
            target: "Games".to_string(),
            scope: FeedbackScope::Category,
            created_at: 1,
        }],
        ..Default::default()
    };
    let p = UserAffinityProfile::from_signals_with_sources(
        &raw,
        &catalog,
        10,
        AffinitySources {
            local: false,
            github: true,
        },
    );
    assert!(!p.has_signals);
    assert_eq!(p.explicit_local_ids.len(), 3);
    assert!(p.dismissed_categories.contains("games"));
}

#[test]
fn dismissed_category_is_penalized_in_boost() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    let mut raw = RawAffinitySignals {
        favorites: vec![("rustdesk/rustdesk".to_string(), now)],
        ..Default::default()
    };
    let jellyfin = catalog[1].to_summary();
    let before =
        UserAffinityProfile::from_signals(&raw, &catalog, now).affinity_boost(&jellyfin);
    raw.feedback = vec![crate::db::FeedFeedback {
        target: "media".to_string(),
        scope: FeedbackScope::Category,
        created_at: now,
    }];
    let after =
        UserAffinityProfile::from_signals(&raw, &catalog, now).affinity_boost(&jellyfin);
    assert!((before - after - 1.5).abs() < 1e-9, "{before} {after}");
}

#[test]
fn seed_similarity_crosses_categories_on_shared_domain_terms() {
    let mut catalog = filler(30);
    catalog.push(cat_item(
        "rustdesk/rustdesk",
        "system",
        "远程控制与局域网传输，Remote control and LAN file transfer",
        &["远程控制", "局域网传输"],
    ));
    catalog.push(cat_item(
        "landrop/landrop",
        "network",
        "局域网传输与远程控制工具，LAN file transfer with remote control",
        &["局域网传输"],
    ));
    let now = 1_700_000_000i64;
    let raw = RawAffinitySignals {
        favorites: vec![("rustdesk/rustdesk".to_string(), now)],
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    let a = catalog[30].to_summary();
    let b = catalog[31].to_summary();
    let sim = profile.seed_similarity(&a, &b);
    assert!(sim >= 0.28, "sim = {sim}");
    let unrelated = catalog[0].to_summary();
    assert!(profile.seed_similarity(&a, &unrelated) < 0.28);
}

#[test]
fn view_weight_uses_burst_debounce_and_log2_with_cap() {
    let now = 1_700_000_000i64;
    // 1. 单次即刻浏览：log2(2) * 0.6 = 0.6
    let w1 = compute_effective_view_weight(&[now], now);
    assert!((w1 - 0.6).abs() < 1e-9, "单次浏览应保持 0.6，实际 {w1}");

    // 2. 5 分钟内连续多次：防抖合并为 1 次
    let w_burst = compute_effective_view_weight(&[now - 200, now - 100, now], now);
    assert!(
        (w_burst - w1).abs() < 0.005,
        "5 分钟内突发浏览应合并为约 1 次，实际 {w_burst}"
    );

    // 3. 间隔超过 5 分钟的 3 次浏览：log2(4) * 0.6 = 1.2
    let w3 = compute_effective_view_weight(&[now - 800, now - 400, now], now);
    assert!(
        (w3 - 1.2).abs() < 0.005,
        "3 次有效浏览应约为 1.2，实际 {w3}"
    );

    // 4. 极大量浏览封顶于 0.6 * 3.5 = 2.1，不会压倒收藏/安装
    let many: Vec<i64> = (0..50).map(|i| now - i * 400).collect();
    let w_many = compute_effective_view_weight(&many, now);
    assert!(
        (w_many - 2.1).abs() < 1e-9,
        "超量浏览应封顶 2.1，实际 {w_many}"
    );
}

#[test]
fn duplicate_views_of_single_app_count_as_one_signal_and_scale_logarithmically() {
    let catalog = sample_catalog();
    let now = 1_700_000_000i64;
    // 同一应用浏览 10 次（间隔 10 分钟），仅计 1 个 signal_count，且不标为 known
    let views_many: Vec<(String, i64)> = (0..10)
        .map(|i| ("mpv-player/mpv".to_string(), now - i * 600))
        .collect();
    let raw = RawAffinitySignals {
        views: views_many,
        ..Default::default()
    };
    let profile = UserAffinityProfile::from_signals(&raw, &catalog, now);
    assert_eq!(
        profile.signal_count, 1,
        "同一应用多次浏览不得虚增 signal_count"
    );
    assert!(!profile.known_ids.contains("mpv-player/mpv"));
    assert!(
        profile
            .category_weights
            .get("media")
            .copied()
            .unwrap_or(0.0)
            > 0.0
    );

    // 与仅浏览 1 次相比，category_weight（软饱和归一化前受单类饱和影响）更高，且增量呈次线性收敛
    let raw_one = RawAffinitySignals {
        views: vec![("mpv-player/mpv".to_string(), now)],
        ..Default::default()
    };
    let profile_one = UserAffinityProfile::from_signals(&raw_one, &catalog, now);
    assert!(
        profile.category_weights["media"] > profile_one.category_weights["media"],
        "多次有效浏览的分类置信度应高于单次浏览"
    );
}

#[test]
fn explain_similarity_reasons_never_emits_false_category_across_categories() {
    let mut seed_item = cat_item("acme/one", "dev", "generic utility alpha", &[]);
    seed_item.owner = "alice".to_string();
    let mut cand_item = cat_item("acme/two", "media", "generic utility beta", &[]);
    cand_item.owner = "bob".to_string();

    let seed = seed_item.to_summary();
    let cand = cand_item.to_summary();
    // 构造所有共享词元 IDF 均低于阈值 (< 0.5) 的场景，验证跨分类不伪造 Reason::Category。
    let idf = CatalogIdf::default();
    let seed_toks = similarity_tokens(&seed, None);
    let reasons = explain_similarity_reasons(&seed_toks, &cand, &idf, None);
    assert!(
        !reasons.iter().any(|r| matches!(r, Reason::Category { .. })),
        "跨分类候选不得产出同分类理由: {reasons:?}"
    );
}
