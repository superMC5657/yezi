use super::*;
use crate::stores::select_platform_counts;
use crate::test_support::wait_until;
use crate::theme;
use gpui::{size, AppContext as _, TestAppContext, VisualTestContext};
use gpui_component::Root;
use yezi_core::github::models::CatalogItem;
use yezi_core::runtime::BootstrapOptions;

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
    opts.register_protocol = false;
    let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
    crate::test_support::use_offline_catalog_fixture(&core);

    // 25 dev apps (> 20 per page) + 3 media apps
    let mut items: Vec<CatalogItem> = (0..25)
        .map(|i| CatalogItem {
            release_repo: None,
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
            released_at: None,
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
            release_repo: None,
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
            released_at: None,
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
    let mut extra = items[0].clone();
    extra.id = "acme/example-ai".to_string();
    extra.repo = "example-ai".to_string();
    extra.category = "ai".to_string();
    extra.category_name = "ai".to_string();
    items.push(extra);
    core.state.catalog.set_collected_items(items);

    let ((store, view), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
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

            let st_win = store.clone();

            let v = cx.new(|cx| CategoriesView::new(st_win, window, cx));

            ((store, v.clone()), Root::new(v, window, cx))
        });

    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(1000.0), px(720.0)));
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });

    // 大厅：宽窗口双栏等大，窄窗口单列，卡片都不会越出内容区。
    let card = |vcx: &mut VisualTestContext, id: &str| {
        let selector: &'static str = format!("category-card-{id}").leak();
        vcx.debug_bounds(selector).unwrap()
    };
    let first = card(&mut vcx, "dev");
    for (row, pair) in CATEGORY_KEYS.chunks(2).enumerate() {
        let (left, right) = (card(&mut vcx, pair[0]), card(&mut vcx, pair[1]));
        assert_eq!(left.left(), first.left(), "row {row}");
        assert_eq!(left.top(), right.top(), "row {row}");
        assert_eq!(left.size, first.size, "row {row}");
        assert_eq!(right.size, first.size, "row {row}");
        assert_eq!(right.right(), px(1000.0), "row {row}");
    }
    vcx.simulate_resize(size(px(700.0), px(1400.0)));
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    for pair in CATEGORY_KEYS.windows(2) {
        let (above, below) = (card(&mut vcx, pair[0]), card(&mut vcx, pair[1]));
        assert!(above.bottom() < below.top());
        assert_eq!((below.left(), below.right()), (px(0.0), px(700.0)));
    }
    vcx.simulate_resize(size(px(1000.0), px(720.0)));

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

    view.update(&mut vcx, |v, cx| {
        v.select_category(Some("ai".to_string()), cx);
        assert_eq!(v.selected_header_count(None, cx), 1);
    });

    // Leaving the route drops back to the hall
    store.update(&mut vcx, |s, cx| s.navigate(ViewType::Latest, cx));
    cx.run_until_parked();
    cx.read(|cx| assert!(view.read(cx).selected_category().is_none()));
}
