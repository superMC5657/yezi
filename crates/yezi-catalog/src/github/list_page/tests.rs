use super::*;
use crate::github::CatalogService;
use crate::test_support::{serve_concurrent, Reply};

const TOKEN: &str = "synthetic-list-credential";

fn list_node(name: &str) -> Value {
    json!({"owner":{"login":"acme"},"name":name,"isPrivate":false,"visibility":"PUBLIC",
        "stargazerCount":1,"forkCount":0,"repositoryTopics":{"nodes":[]}})
}

/// 模拟服务只接受自己发出的偏移游标，便于核对跳页和回看时的探路次数。
#[tokio::test]
async fn deep_pages_reuse_nearest_checkpoint_for_search_and_stars() {
    let srv = serve_concurrent(|raw| async move {
        let sent: Value = serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
        let query = sent["query"].as_str().unwrap();
        assert!(!query.contains("latestRelease") && !query.contains("releaseAssets"));
        assert!(query.contains("rateLimit { cost }"));
        let vars = &sent["variables"];
        let offset = vars["after"].as_str().map_or(0, |s| {
            s.strip_prefix("cursor-").unwrap().parse::<u64>().unwrap()
        });
        let end = offset + vars["first"].as_u64().unwrap();
        let mut page =
            json!({"pageInfo":{"hasNextPage":true, "endCursor":format!("cursor-{end}")}});
        if vars["rows"] == true {
            page["nodes"] = json!([list_node(&format!("row-{offset}"))]);
        }
        Reply::ok(json!({"data":{"search":page,"viewer":{"starredRepositories":page}}}).to_string())
    })
    .await;
    let svc = CatalogService::new_empty();
    for stars in [false, true] {
        for (page, expected) in [(8, 3), (9, 1), (8, 1), (12, 2), (6, 1), (1, 1), (8, 3)] {
            let list = if stars {
                List::starred(None)
            } else {
                List::Search("tool")
            };
            let before = srv.hits();
            let result = svc
                .list_page(list, TOKEN, page, 20, Some(&srv.base))
                .await
                .unwrap();
            assert_eq!(result.rows[0]["name"], format!("row-{}", (page - 1) * 20));
            assert_eq!(srv.hits() - before, expected, "page {page} stars {stars}");
        }
    }
}

#[test]
fn late_list_pages_and_failed_probes_do_not_replace_newer_checkpoints() {
    let cache = ListCursors::default();
    let key = CursorKey {
        auth: CredentialKey::current(Some(TOKEN)),
        list: "list".into(),
        size: 20,
    };
    let fresh = || {
        Ok(ListPage {
            rows: vec![],
            has_more: true,
            stale: false,
            failure: None,
            generation: Default::default(),
        })
    };
    let mut old = cache.begin(&key, 20);
    old.advance(20, "obsolete");
    let mut first = cache.begin(&key, 0);
    first.advance(20, "current");
    let current = cache.finish(key.clone(), 1, first, fresh()).unwrap();
    let check = || current.generation.check();
    assert!(cache.finish(key.clone(), 2, old, fresh()).unwrap().stale);
    assert!(check().is_ok());
    let mut probe = cache.begin(&key, 80);
    assert!(check().is_err(), "superseded while resolving icons");
    assert_eq!(probe.after.as_deref(), Some("current"));
    probe.advance(60, "partial");
    assert!(cache
        .finish(key.clone(), 5, probe, Err(invalid_page()))
        .is_err());
    let next = cache.begin(&key, 80);
    assert_eq!(next.after.as_deref(), Some("current"));
    assert!(cache
        .finish(key.clone(), 2, next, Err(invalid_page()))
        .is_err());
    let second = cache.begin(&key, 20);
    cache.finish(key.clone(), 2, second, fresh()).unwrap();
    let late = cache.begin(&key, 20);
    let denied = cache.begin(&key, 20);
    let next = cache.begin(&key, 20);
    assert!(matches!(
        cache.finish(key.clone(), 2, denied, Err(GqlError::Unauthorized)),
        Err(GqlError::Unauthorized)
    ));
    assert!(
        cache
            .finish(key.clone(), 2, late, Err(invalid_page()))
            .unwrap()
            .stale
    );
    assert!(cache
        .finish(key.clone(), 2, next, Err(GqlError::HttpStatus(404)))
        .is_err());
    assert!(cache.begin(&key, 20).after.is_none());
}

#[test]
fn cursor_history_is_bounded_and_stale_fallback_preserves_rows() {
    let cache = ListCursors::default();
    let key = CursorKey {
        auth: CredentialKey::current(Some(TOKEN)),
        list: "search".into(),
        size: 20,
    };
    let mut attempt = cache.begin(&key, 0);
    for i in 1..=9 {
        attempt.advance(20, &format!("c{i}"));
    }
    let fresh = ListPage {
        rows: vec![list_node("test")],
        has_more: true,
        stale: false,
        failure: None,
        generation: Default::default(),
    };
    cache.finish(key.clone(), 9, attempt, Ok(fresh)).unwrap();
    assert!(cache.begin(&key, 20).after.is_none());
    assert_eq!(cache.begin(&key, 40).after.as_deref(), Some("c2"));
    let retry = cache.begin(&key, 160);
    let stale = cache.finish(key, 9, retry, Err(GqlError::RateLimited));
    let stale = stale.unwrap();
    assert!(stale.stale);
    assert_eq!(stale.failure, Some(GqlError::RateLimited));
    assert_eq!(stale.rows.len(), 1);
}

#[test]
fn starred_target_selects_matching_variables_query_and_connection() {
    let data = json!({"viewer":{"starredRepositories":1}, "user":{"starredRepositories":2}});
    for login in [None, Some("  ")] {
        let list = List::starred(login);
        assert_eq!(list.variables(), json!({}));
        assert!(!list.query().contains("$login"));
        assert_eq!(list.connection(&data), 1);
    }
    let list = List::starred(Some(" acme "));
    assert_eq!(list.variables(), json!({"login":"acme"}));
    assert!(list.query().contains("user(login:$login)"));
    assert_eq!(list.connection(&data), 2);
}
