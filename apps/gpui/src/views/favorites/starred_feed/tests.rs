use super::*;
use gpui::TestAppContext;
use yezi_core::events::CoreEvent;
use yezi_core::models::AppCore;
use yezi_core::oauth::OAuthUser;

fn star_app(id: &str, platforms: Vec<&str>) -> AppSummary {
    AppSummary {
        core: AppCore {
            id: id.to_string(),
            name: id.to_string(),
            description_en: None,
            owner: "acme".to_string(),
            repo: id.to_string(),
            icon: String::new(),
            icon_bg: String::new(),
            description: "desc".to_string(),
            stars: 100,
            forks: 5,
            license: "MIT".to_string(),
            latest_version: "1.0.0".to_string(),
            category: "dev".to_string(),
            category_name: "dev".to_string(),
            is_verified: true,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: None,
            platforms: platforms.into_iter().map(str::to_string).collect(),
            is_cataloged: Some(true),
            source: None,
            status: None,
            added_at: None,
            released_at: None,
            alternatives: Vec::new(),
        },
    }
}

#[gpui::test]
fn private_me_starred_cache_clears_immediately_on_logout_and_oauth_expired(
    cx: &mut TestAppContext,
) {
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        let store = AppStore::init(cx);
        store.update(cx, |s, _| {
            s.library.oauth_user = Some(OAuthUser {
                login: "Alice".to_string(),
                avatar_url: String::new(),
                has_list_scope: true,
                has_org_scope: true,
                is_expired: false,
            });
            let key = crate::stores::self_query_key("Alice");
            s.starred_session.remember_query(StarredQueryMemory {
                target: StarredTarget {
                    username: None,
                    key: key.clone(),
                    input: String::new(),
                },
                pages: 1,
                has_more: false,
                empty_pages: Vec::new(),
                page_ids: Vec::new(),
            });
            s.starred_session.write_page(
                &key,
                1,
                &[star_app("acme/private-repo", vec!["windows"])],
                false,
                1_000,
            );
            // Also store a public query to ensure it stays intact when private clears.
            s.starred_session.remember_query(StarredQueryMemory {
                target: StarredTarget {
                    username: Some("torvalds".to_string()),
                    key: "user:torvalds".to_string(),
                    input: "torvalds".to_string(),
                },
                pages: 1,
                has_more: false,
                empty_pages: Vec::new(),
                page_ids: Vec::new(),
            });
        });
        store
    });

    cx.read(|cx| {
        let s = store.read(cx);
        assert_eq!(s.starred_session.private_memory_count(), 1);
        assert_eq!(s.starred_session.private_page_count(), 1);
        assert_eq!(s.starred_session.memory_count(), 2);
    });

    // 1. CoreEvent::OAuthExpired immediately clears `@me:` private Star cache
    store.update(cx, |s, cx| {
        s.handle_core_event(&CoreEvent::OAuthExpired, cx);
    });
    cx.read(|cx| {
        let s = store.read(cx);
        assert_eq!(s.starred_session.private_memory_count(), 0);
        assert_eq!(s.starred_session.private_page_count(), 0);
        assert!(s
            .starred_session
            .get_query_memory("user:torvalds")
            .is_some());
    });

    // 2. Switching account also clears old `@me:` private cache
    store.update(cx, |s, cx| {
        let snapshot = |generation, login: &str| yezi_core::runtime::RuntimeSnapshot {
            downloads: vec![],
            generation,
            cached_updates: None,
            plugin_revision: 0,
            quota_revision: 0,
            host_quotas: None,
            oauth_user: Some(Some(OAuthUser {
                login: login.into(),
                avatar_url: String::new(),
                has_list_scope: true,
                has_org_scope: true,
                is_expired: false,
            })),
        };
        s.handle_resync_snapshot(&snapshot(2, "Bob"), cx);
        let key_bob = crate::stores::self_query_key("Bob");
        s.starred_session.write_page(
            "user:bob",
            1,
            &[star_app("bob/secret", vec![])],
            false,
            1_000,
        );
        s.starred_session.write_page(
            "user:other",
            1,
            &[star_app("org/public", vec![])],
            false,
            1_000,
        );
        s.enrich_cache.record_private_repos(&["Bob/Secret".into()]);
        s.starred_session.write_page(
            &key_bob,
            1,
            &[star_app("bob/secret", vec!["linux"])],
            false,
            2_000,
        );
        assert_eq!(s.starred_session.private_page_count(), 1);

        s.handle_resync_snapshot(&snapshot(3, "Carol"), cx);
        assert_eq!(s.starred_session.private_page_count(), 0);
        assert!(s.starred_session.read_page("user:bob", 1, 2_001).is_none());
        assert!(s
            .starred_session
            .read_page("user:other", 1, 2_001)
            .is_some());
    });
}

#[gpui::test]
fn expired_login_cannot_restore_or_request_private_stars(cx: &mut TestAppContext) {
    let ((store, feed), _) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, _| {
                s.library.oauth_user = Some(OAuthUser {
                    login: "Alice".into(),
                    avatar_url: String::new(),
                    has_list_scope: true,
                    has_org_scope: false,
                    is_expired: false,
                });
            });

            let feed = cx.new(|cx| StarredFeed::new(store.clone(), window, cx));
            ((store, feed), gpui::Empty)
        });
    feed.update(cx, |feed, cx| {
        feed.set_test_rows(
            crate::stores::self_query_key("Alice"),
            vec![star_app("alice/secret", vec!["windows"])],
            false,
            cx,
        )
    });
    // A late continuation must lose its write authority even on same-login recovery.
    let (pending, target) = feed.update(cx, |feed, _| {
        feed.loading_more = true;
        (feed.query_gen, feed.active_target.clone().unwrap())
    });
    store.update(cx, |s, cx| {
        s.handle_pumped_event(&CoreEvent::OAuthExpired, true, cx)
    });
    feed.update(cx, |feed, cx| {
        assert!(!feed.accepts_page(pending, &target, cx));
        assert!(feed.accepts_page(feed.query_gen, &target, cx));
        assert!(feed.rows().is_empty());
        assert!(feed.active_target.is_none());
        assert!(!feed.loading_more);
    });
    store.update(cx, |s, cx| {
        s.library.oauth_user.as_mut().unwrap().is_expired = true;
        cx.notify();
    });
    feed.update(cx, |feed, cx| {
        assert!(feed.rows().is_empty());
        feed.auto_restored = false;
        feed.try_restore_initial(true, cx);
        assert!(feed.query_key().is_none());
        feed.handle_query(cx);
        assert!(feed.query_key().is_none());
        feed.input_text = "Alice".into();
        feed.handle_query(cx);
        assert_eq!(feed.query_key(), Some("user:alice"));
    });
}

#[gpui::test]
fn stale_star_page_only_retries_temporary_other_on_explicit_sync(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
    let mut opts = yezi_core::runtime::BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(dir.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
    crate::test_support::use_offline_catalog_fixture(&core);
    core.state
        .db()
        .unwrap()
        .patch_repo_card_platforms(
            "acme/slow",
            "acme",
            "slow",
            &["linux".to_string()],
            Some("v1"),
            false,
        )
        .unwrap();
    let ((store, feed), _) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            YeziGlobal::init(cx, core, tokio);
            let store = AppStore::init(cx);
            let feed = cx.new(|cx| StarredFeed::new(store.clone(), window, cx));
            ((store, feed), gpui::Empty)
        });
    crate::test_support::wait_until(cx, |cx| store.read(cx).is_startup_loaded());
    // 两个世代都在第一个回调交付前认领同一仓库。
    feed.update(cx, |v, cx| {
        let mut row = star_app("acme/slow", vec![]);
        row.core.is_cataloged = Some(false);
        v.rows = vec![row];
        v.backfill_platforms(&v.rows, false, cx);
        v.query_gen += 1;
        v.backfill_platforms(&v.rows, false, cx);
    });
    crate::test_support::wait_until(cx, |cx| feed.read(cx).rows[0].core.platforms == ["linux"]);
    let id = "invalid-coordinate";
    let mut row = star_app(id, vec![]);
    row.core.is_cataloged = Some(false);
    feed.update(cx, |v, cx| {
        v.rows = vec![row];
        v.backfill_platforms(&v.rows, false, cx);
    });
    crate::test_support::wait_until(cx, |cx| {
        store
            .read(cx)
            .platform_filter
            .resolved_other_ids
            .contains(id)
    });
    feed.update(cx, |v, cx| {
        v.keep_visible_stale_page(false, cx);
        assert!(store.read(cx).platform_filter.inflight_backfill.is_empty());
        v.keep_visible_stale_page(true, cx);
        assert!(store
            .read(cx)
            .platform_filter
            .inflight_backfill
            .contains(id));
        assert_eq!(v.rows[0].core.id, id);
    });
    crate::test_support::wait_until(cx, |cx| {
        store.read(cx).platform_filter.inflight_backfill.is_empty()
    });
}

#[test]
fn l2_restore_marks_every_non_last_page_as_having_more() {
    assert!(l2_page_has_more(1, 3, false));
    assert!(l2_page_has_more(2, 3, false));
    assert!(!l2_page_has_more(3, 3, false));
    assert!(l2_page_has_more(3, 3, true));
}

#[test]
fn favoritable_ids_only_include_unfavorited_cataloged_rows() {
    let mut uncataloged = star_app("acme/raw", vec!["windows"]);
    uncataloged.core.is_cataloged = Some(false);
    let rows = vec![
        star_app("acme/a", vec!["windows"]),
        star_app("Acme/A", vec!["windows"]),
        star_app("acme/b", vec!["linux"]),
        uncataloged,
    ];
    let favs: std::collections::BTreeSet<String> =
        [canonical_lookup_id("acme/b")].into_iter().collect();
    assert_eq!(
        favoritable_cataloged_ids(&rows, &favs),
        vec![canonical_lookup_id("acme/a")]
    );
}

#[test]
fn near_bottom_only_paginates_online_on_active_starred_tab() {
    assert!(near_bottom_triggers_starred_paging(
        ViewType::Favorites,
        true
    ));
    assert!(!near_bottom_triggers_starred_paging(
        ViewType::Favorites,
        false
    ));
    assert!(!near_bottom_triggers_starred_paging(ViewType::Home, true));
}

#[test]
fn starred_feed_footer_count_uses_filtered_rows_length() {
    let rows = vec![
        star_app("acme/a", vec!["windows"]),
        star_app("acme/b", vec!["windows"]),
    ];
    assert_eq!(starred_footer_count(&rows), 2);
    assert_eq!(starred_footer_count(&[]), 0);
}

#[test]
fn snapshot_age_rejects_clock_rollback_and_preserves_expiry() {
    assert_eq!(snapshot_time(1, 999), None);
    assert_eq!(snapshot_time(i64::MAX, 999), None);
    assert_eq!(
        snapshot_time(1, STARRED_L2_TTL_MS + 999),
        Some((1000, true))
    );
    assert_eq!(
        snapshot_time(1, STARRED_L2_TTL_MS + 1000),
        Some((1000, false))
    );
}

#[test]
fn sync_markers_expire_with_query_memory_and_disk_restore() {
    let mut session = crate::stores::StarredSessionStore::new();
    for i in 0..16 {
        let target = StarredTarget::resolve(&format!("owner{i}"), None).unwrap();
        session.mark_network_synced(&target.key);
        session.remember_query(StarredQueryMemory {
            target,
            pages: 1,
            has_more: false,
            empty_pages: vec![],
            page_ids: vec![],
        });
    }
    assert!(!session.is_network_synced("user:owner0"));
    assert!(session.is_network_synced("user:owner1"));
    session.invalidate_network_sync("user:owner1");
    assert!(!session.is_network_synced("user:owner1"));
}

#[test]
fn stale_starred_network_page_preserves_memory_and_sync_status() {
    let mut session = crate::stores::StarredSessionStore::new();
    let key = "acme";
    session.write_page(
        key,
        1,
        &[star_app("acme/current", vec!["windows"])],
        true,
        100,
    );
    let mut result = yezi_core::models::StarredPageResult {
        rows: vec![star_app("acme/other", vec![])],
        has_more: false,
        is_stale: Some(true),
        private_ids: vec![],
        confirmed_other_ids: vec![],
    };
    session.record_network_page(key, 1, &result, 200);
    let (rows, more, _) = session.read_page(key, 1, 210).unwrap();
    assert_eq!(rows[0].core.id, "acme/current");
    assert!(more && !session.is_network_synced(key));
    result.is_stale = None;
    session.record_network_page(key, 1, &result, 300);
    assert!(session.is_network_synced(key));
    assert_eq!(
        session.read_page(key, 1, 310).unwrap().0[0].core.id,
        "acme/other"
    );
    result.is_stale = Some(true);
    session.record_network_page(key, 2, &result, 320);
    result.is_stale = None;
    session.record_network_page(key, 3, &result, 330);
    assert!(!session.is_network_synced(key));
    session.record_network_page(key, 1, &result, 340);
    assert!(session.is_network_synced(key));
    let me = StarredTarget::resolve("", Some("Alice")).unwrap();
    assert_eq!(me.owner_scope(), "@me:alice");
}
