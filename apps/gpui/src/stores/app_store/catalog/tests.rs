use super::*;
use crate::app_runtime::spawn_core_event_pump;
use crate::stores::tests::{make_custom_entry, make_summary, make_test_core};
use crate::test_support::wait_until;
use crate::views::search::SearchResultsView;
use gpui::TestAppContext;
use yezi_core::db::catalog::StoredCatalogSnapshot;

#[gpui::test]
fn active_local_search_tracks_added_and_removed_catalog_source(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let (store, _pump) = cx.update(|cx| {
        YeziGlobal::init(cx, Arc::clone(&core), tokio);
        let pump = spawn_core_event_pump(cx);
        let store = AppStore::init(cx);
        store.update(cx, |s, _| s.icon_store = None);
        (store, pump)
    });
    wait_until(cx, |cx| store.read(cx).is_startup_loaded());
    let (_search_view, _) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let view = cx.new(|cx| SearchResultsView::new(store.clone(), window, cx));
            (view, gpui::Empty)
        });

    let query = "multi-source-needle";
    let added = "acme/multi-source-needle";
    let online = "acme/online-only";
    store.update(cx, |s, cx| s.submit_catalog_search(query.to_string(), cx));
    wait_until(cx, |cx| !store.read(cx).search.is_searching_local);
    store.update(cx, |s, cx| s.navigate(ViewType::Settings, cx));
    cx.run_until_parked();
    let (online_seq, online_id) = store.update(cx, |s, cx| {
        let online_session = s.search.begin_online_search(query, 123);
        s.set_online_apps(vec![make_summary(online, &["linux"])], cx);
        online_session
    });

    crate::frame_trace::enable_for_test();
    let source = "https://example.org/additional.json";
    {
        let db = core.state.db().unwrap();
        let item = make_custom_entry(added, "draft", false, &["linux"]).item;
        db.with_immediate_transaction(|| {
            db.save_catalog_snapshot_in_tx(
                source,
                &StoredCatalogSnapshot {
                    items: vec![item],
                    etag: None,
                    trusted: false,
                },
            )
        })
        .unwrap();
    }
    core.settings()
        .save_setting(
            "catalog_source_urls",
            &serde_json::json!([source]).to_string(),
        )
        .unwrap();

    let is_visible = |cx: &App| {
        store
            .read(cx)
            .catalog
            .search_local_apps
            .iter()
            .any(|app| app.core.id == added)
    };
    wait_until(cx, |cx| {
        let s = store.read(cx);
        s.search.is_searching_local
            && s.catalog
                .full_catalog_apps
                .iter()
                .any(|app| app.core.id == added)
    });
    cx.read(|cx| {
        assert!(!is_visible(cx), "an offscreen search must not publish");
        assert_eq!(crate::frame_trace::value("24.search.local.started"), 0);
        assert_eq!(store.read(cx).current_view(), ViewType::Settings);
    });
    store.update(cx, |s, cx| s.navigate(ViewType::Home, cx));
    wait_until(cx, is_visible);
    assert_eq!(crate::frame_trace::value("24.search.local.started"), 1);

    let older = store.update(cx, |s, _| s.search.begin_local_search());
    core.settings()
        .save_setting("catalog_source_urls", "[]")
        .unwrap();
    wait_until(cx, |cx| {
        !is_visible(cx) && !store.read(cx).search.is_searching_local
    });

    assert_eq!(crate::frame_trace::value("24.search.local.started"), 2);
    store.update(cx, |s, cx| {
        s.finish_local_catalog_search(older, Ok(vec![make_summary(added, &["linux"])]), cx);
        assert!(s.catalog.search_local_apps.is_empty());
        assert_eq!(s.catalog.search_query, query);
        assert_eq!(s.current_view(), ViewType::Home);
        assert_eq!(s.search.search_seq, online_seq);
        assert_eq!(s.search.current_search_id, online_id);
        assert!(s.search.is_searching_online);
        assert_eq!(s.catalog.online_apps.len(), 1);
        assert_eq!(s.catalog.online_apps[0].core.id, online);
    });
}

#[gpui::test]
fn dropped_local_results_do_not_settle_newer_or_cleared_queries(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let store = cx.new(|cx| AppStore::new(cx));
        store.update(cx, |s, cx| {
            s.set_search_query("old", cx);
            let old = s.search.begin_local_search();
            s.set_search_query("new", cx);
            let new = s.search.begin_local_search();
            s.finish_local_catalog_search(old, Err(yezi_core::AppError::new("stale failure")), cx);
            assert!(s.search.is_searching_local);

            s.set_search_query("  ", cx);
            assert!(!s.search.is_searching_local);
            s.finish_local_catalog_search(new, Ok(vec![make_summary("acme/new", &[])]), cx);
            assert!(s.catalog.search_local_apps.is_empty());
        });
    });
}
