use super::*;
use crate::test_support::wait_until;
use crate::theme;
use gpui::{size, AppContext as _, TestAppContext, VisualTestContext};
use gpui_component::Root;
use yezi_core::github::models::CatalogItem;
use yezi_core::runtime::BootstrapOptions;

#[test]
fn bento_rows_fill_twelve_column_grid_without_empty_slots() {
    assert_eq!(bento_row_sizes(10, 4), vec![2, 4, 4]);
    assert_eq!(bento_row_sizes(10, 2), vec![2, 2, 2, 2, 2]);
    assert_eq!(bento_row_sizes(10, 1), vec![1; 10]);
    assert_eq!(bento_row_sizes(8, 4), vec![4, 4]);
    assert!(bento_row_sizes(0, 4).is_empty());
}

#[gpui::test]
fn categories_view_hall_count_matches_detail_badge_and_restores_sidebar_on_back(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut opts = BootstrapOptions::new(tokio.handle().clone());
    opts.data_dir = Some(dir.path().to_path_buf());
    opts.background_tasks = false;
    opts.init_logger = false;
    let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
    crate::test_support::use_offline_catalog_fixture(&core);

    // 25 dev apps (> 20 per page) + 3 media apps
    let mut items: Vec<CatalogItem> = (0..25)
        .map(|i| CatalogItem {
            id: format!("acme/dev-{i}"),
            name: format!("Dev {i}"),
            owner: "acme".to_string(),
            repo: format!("dev-{i}"),
            icon: String::new(),
            icon_bg: String::new(),
            description: format!("Dev tool {i}"),
            description_en: Some(format!("Dev tool {i}")),
            category: "dev".to_string(),
            category_name: "开发工具".to_string(),
            aliases: vec![],
            alternatives: vec![],
            default_version: "1.0.0".to_string(),
            added_at: None,
            license: "MIT".to_string(),
            stars: 100 + i as u64,
            forks: 1,
            is_verified: true,
            homepage: None,
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: vec!["windows".to_string()],
            identifiers: Default::default(),
        })
        .collect();
    for i in 0..3 {
        items.push(CatalogItem {
            id: format!("acme/media-{i}"),
            name: format!("Media {i}"),
            owner: "acme".to_string(),
            repo: format!("media-{i}"),
            icon: String::new(),
            icon_bg: String::new(),
            description: format!("Media app {i}"),
            description_en: None,
            category: "media".to_string(),
            category_name: "影音视听".to_string(),
            aliases: vec![],
            alternatives: vec![],
            default_version: "1.0.0".to_string(),
            added_at: None,
            license: "MIT".to_string(),
            stars: 50,
            forks: 1,
            is_verified: true,
            homepage: None,
            install_dirs: vec![],
            search_subdirs: vec![],
            publishers: vec![],
            platforms: vec!["macos".to_string()],
            identifiers: Default::default(),
        });
    }
    core.state.catalog.set_collected_items(items);

    let (store, view, handle) = cx.update(|cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::ZhCn);
        theme::init(cx);
        YeziGlobal::init(cx, Arc::clone(&core), tokio);
        let store = AppStore::init(cx);
        store.update(cx, |s, cx| {
            s.catalog
                .set_full_catalog_apps(core.state.catalog.merged_summaries());
            s.navigate(ViewType::Categories, cx);
        });

        let mut slot = None;
        let st_win = store.clone();
        let handle = cx
            .open_window(Default::default(), |window, cx| {
                let v = cx.new(|cx| CategoriesView::new(st_win, window, cx));
                slot = Some(v.clone());
                cx.new(|cx| Root::new(v, window, cx))
            })
            .unwrap();
        (store, slot.unwrap(), handle)
    });

    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(1000.0), px(720.0)));
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });

    // Hall state reports None -> full catalog counts
    let all_summaries = core.state.catalog.merged_summaries();
    let expected_all = select_platform_counts(&all_summaries, &HashSet::new());
    let dev_summaries: Vec<AppSummary> = all_summaries
        .iter()
        .filter(|a| a.core.category == "dev")
        .cloned()
        .collect();
    assert!(dev_summaries.len() >= 25);
    let expected_dev = select_platform_counts(&dev_summaries, &HashSet::new());

    cx.read(|cx| {
        assert!(store
            .read(cx)
            .platform_filter
            .view_platform_counts
            .is_none());
        let sb = store.read(cx).sidebar_platform_counts();
        assert_eq!(sb.windows, expected_all.windows);
        assert_eq!(sb.macos, expected_all.macos);
    });

    // Keyboard entry into "dev" -> CountBadge is the backend count (not page size).
    crate::components::app_card::press_card_key(&mut vcx, "tab");
    crate::components::app_card::press_card_key(&mut vcx, "space");
    cx.read(|cx| assert_eq!(view.read(cx).selected_category(), Some("dev")));
    wait_until(cx, |cx| !view.read(cx).loading);
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).current_category_count(cx),
            dev_summaries.len()
        );
        let sb = store.read(cx).sidebar_platform_counts();
        assert_eq!(sb.windows, expected_dev.windows);
        assert_eq!(sb.macos, expected_dev.macos);
    });

    // Back to hall -> sidebar restores full catalog counts (None slot)
    view.update(&mut vcx, |v, cx| {
        v.select_category(None, cx);
    });
    cx.read(|cx| {
        assert!(store
            .read(cx)
            .platform_filter
            .view_platform_counts
            .is_none());
        let sb = store.read(cx).sidebar_platform_counts();
        assert_eq!(sb.windows, expected_all.windows);
        assert_eq!(sb.macos, expected_all.macos);
    });

    // Same-category re-entry re-reports counts even when the slot was cleared meanwhile
    view.update(&mut vcx, |v, cx| {
        v.select_category(Some("dev".to_string()), cx);
    });
    wait_until(cx, |cx| !view.read(cx).loading);
    store.update(&mut vcx, |s, cx| {
        s.report_view_platform_counts(ViewType::Categories, None, cx);
    });
    view.update(&mut vcx, |v, cx| {
        v.last_reported_counts = None;
        v.select_category(Some("dev".to_string()), cx);
    });
    cx.read(|cx| {
        let sb = store.read(cx).sidebar_platform_counts();
        assert_eq!(sb.windows, expected_dev.windows);
    });

    // Leaving the route drops back to the hall
    store.update(&mut vcx, |s, cx| s.navigate(ViewType::Latest, cx));
    cx.run_until_parked();
    cx.read(|cx| assert!(view.read(cx).selected_category().is_none()));
}
