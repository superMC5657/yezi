use super::*;
use crate::app_runtime::{build_tokio_runtime, YeziGlobal};
use crate::modals::init_keybindings;
use crate::theme;
use gpui::{TestAppContext, VisualTestContext};
use gpui_component::Root;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

fn make_rule(app_id: &str, skip: Option<&str>, frozen: bool, hidden: bool) -> UpdateRule {
    UpdateRule {
        app_id: app_id.to_string(),
        skipped_version: skip.map(str::to_string),
        is_frozen: frozen,
        is_hidden: hidden,
        updated_at: 1_700_000_000,
    }
}

#[test]
fn pending_release_hides_late_dismissal_in_rules_and_counts() {
    let mut library = crate::stores::LibraryStore::new();
    library.push_watch_notification(yezi_core::models::WatchUpdatedPayload {
        app_id: "acme/new".into(),
        version: "v2".into(),
    });
    library.dismissed_watches = ["Acme/New", "acme/read"]
        .into_iter()
        .map(|id| WatchDismissedEntry {
            app_id: id.into(),
            version: "v1".into(),
            dismissed_at: 1_700_000_100,
        })
        .collect();
    let visible = library.active_dismissed_watches();
    let rows = filter_rules_and_watches(
        &[],
        &visible,
        RulesTab::Watch,
        "",
        &HashMap::new(),
        &HashMap::new(),
    );
    assert_eq!((rows.counts.all, rows.counts.watch), (1, 1));
    assert_eq!(rows.watches[0].0.app_id, "acme/read");
    assert_eq!(library.dismissed_watches.len(), 2);
}

#[test]
fn rules_five_tab_filtering_and_counts_close() {
    let rules = vec![
        make_rule("acme/alpha", Some("v1.2.0"), false, false),
        make_rule("acme/beta", None, true, false),
        make_rule("acme/gamma", None, false, true),
        make_rule("acme/both", Some("v2.0.0"), true, true),
    ];
    let watches = vec![WatchDismissedEntry {
        app_id: "acme/watch".to_string(),
        version: "v3.0.0".to_string(),
        dismissed_at: 1_700_000_100,
    }];
    let installed = HashMap::new();
    let catalog = HashMap::new();

    let all = filter_rules_and_watches(&rules, &watches, RulesTab::All, "", &installed, &catalog);
    let counts = &all.counts;
    assert_eq!(counts.all, 5);
    assert_eq!(counts.skipped, 2);
    assert_eq!(counts.frozen, 2);
    assert_eq!(counts.hidden, 2);
    assert_eq!(counts.watch, 1);
    assert_eq!(all.rules.len() + all.watches.len(), counts.all);

    let skip = filter_rules_and_watches(
        &rules,
        &watches,
        RulesTab::Skipped,
        "",
        &installed,
        &catalog,
    );
    assert_eq!(skip.rules.len(), counts.skipped);
    assert!(skip.watches.is_empty());

    let frz =
        filter_rules_and_watches(&rules, &watches, RulesTab::Frozen, "", &installed, &catalog);
    assert_eq!(frz.rules.len(), counts.frozen);
    assert!(frz.watches.is_empty());

    let hid =
        filter_rules_and_watches(&rules, &watches, RulesTab::Hidden, "", &installed, &catalog);
    assert_eq!(hid.rules.len(), counts.hidden);
    assert!(hid.watches.is_empty());

    let wat = filter_rules_and_watches(&rules, &watches, RulesTab::Watch, "", &installed, &catalog);
    assert!(wat.rules.is_empty());
    assert_eq!(wat.watches.len(), counts.watch);
}

#[gpui::test]
async fn rules_manager_mutations_emit_zero_global_toasts_and_unhide_refreshes_catalog(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let tokio = build_tokio_runtime().unwrap();
    let seed_app = "microsoft/powertoys";
    let core = tokio.block_on(async {
        let rt = CoreRuntime::bootstrap(BootstrapOptions {
            data_dir: Some(dir.path().to_path_buf()),
            cache_dir: None,
            plugin_resources: None,
            log_dir: None,
            channel: None,
            tokio: tokio.handle().clone(),
            background_tasks: false,
            init_logger: false,
            register_protocol: false,
        })
        .unwrap();
        crate::test_support::use_offline_catalog_fixture(&rt);
        // 先保证内置回退目录已水合进 SQLite，再标记隐藏
        let _ = rt.catalog().search_apps("", None, None).await;
        rt.updates().set_app_hidden(seed_app, true).unwrap();
        Arc::new(rt)
    });

    let store = cx.update(|cx| {
        gpui_component::init(cx);
        init_keybindings(cx);
        Locale::init(cx, Locale::EnUs);
        theme::init(cx);
        YeziGlobal::init(cx, Arc::clone(&core), Arc::clone(&tokio));
        AppStore::init(cx)
    });
    cx.condition(&store, |s, _| s.is_startup_loaded()).await;

    // 隐藏期间 full_catalog_apps 不应包含该应用
    let initially_present = cx.update(|cx| {
        store
            .read(cx)
            .catalog
            .full_catalog_apps
            .iter()
            .any(|a| canonical_lookup_id(&a.core.id) == seed_app)
    });
    assert!(!initially_present);

    let mut modal_entity = None;
    let st = store.clone();
    let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        let m = cx.new(|cx| RulesManagerModal::new(st, window, cx));
        modal_entity = Some(m.clone());

        Root::new(m, window, cx)
    });
    let modal = modal_entity.unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);

    let toast_count_before = cx.update(|cx| {
        store
            .read(cx)
            .toast_store()
            .unwrap()
            .read(cx)
            .toasts()
            .len()
    });

    vcx.update(|_window, cx| {
        modal.update(cx, |m, cx| {
            // 锁定 & 跳过版本仅写页脚 InlineNotice，零全局 Toast
            assert!(m.set_rule_frozen(seed_app, true, cx));
            assert!(m.set_rule_skip_version(seed_app, Some("v1.0.0"), cx));
            m.set_rule_hidden(seed_app, false, cx);
        });
    });

    cx.condition(&store, |s, _| {
        s.catalog
            .full_catalog_apps
            .iter()
            .any(|a| canonical_lookup_id(&a.core.id) == seed_app)
    })
    .await;

    crate::test_support::wait_until(cx, |cx| {
        modal.read(cx).notice.read(cx).text().is_some()
            && store
                .read(cx)
                .library
                .update_rules
                .iter()
                .any(|rule| canonical_lookup_id(&rule.app_id) == seed_app && rule.is_frozen)
    });

    let toast_count_after = cx.update(|cx| {
        store
            .read(cx)
            .toast_store()
            .unwrap()
            .read(cx)
            .toasts()
            .len()
    });
    assert_eq!(toast_count_after, toast_count_before);
    let footer_msg = cx.update(|cx| {
        modal
            .read(cx)
            .notice_entity()
            .read(cx)
            .text()
            .map(|s| s.to_string())
    });
    assert!(footer_msg.is_some());

    vcx.update(|window, cx| {
        modal.update(cx, |m, cx| m.set_rule_hidden(seed_app, true, cx));
        window.remove_window();
    });
    drop(modal);
    cx.condition(&store, |s, _| {
        !s.catalog
            .full_catalog_apps
            .iter()
            .any(|a| canonical_lookup_id(&a.core.id) == seed_app)
    })
    .await;
}
