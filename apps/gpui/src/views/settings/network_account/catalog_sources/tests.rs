use super::*;
use crate::test_support::wait_until;
use gpui::{size, Modifiers, VisualTestContext};
use gpui_component::Root;
use yezi_core::models::CatalogSourceFailure;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

const A: &str = "https://first.example.org/catalog.json";
const B: &str = "https://second.example.org/catalog.json";
const C: &str = "https://third.example.org/catalog.json";

fn draw(v: &mut VisualTestContext) {
    v.run_until_parked();
    v.update(|window, cx| window.draw(cx).clear(cx));
}

fn click(v: &mut VisualTestContext, id: &'static str) {
    let point = v
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    v.simulate_click(point, Modifiers::none());
    draw(v);
}

// 清单源在写入回执返回后才投影到共享设置，不能用按钮回调返回代替提交。
fn wait_for_sources(cx: &gpui::TestAppContext, store: &Entity<AppStore>, expected: &[&str]) {
    wait_until(cx, |cx| {
        store
            .read(cx)
            .library
            .settings
            .catalog_source_urls
            .as_deref()
            .is_some_and(|saved| saved == expected)
    });
}

fn report(failed_sources: usize) -> SyncCatalogResult {
    SyncCatalogResult {
        updated: true,
        count: 42,
        message: String::new(),
        failed_sources,
        all_failed: false,
        failures: Vec::new(),
        graduated: vec!["acme/tool".into()],
    }
}

#[test]
fn sync_feedback_distinguishes_partial_failure_and_preserves_graduation() {
    for locale in [Locale::ZhCn, Locale::EnUs] {
        let (text, tone) = sync_notice(locale, false, Ok(report(0)));
        assert_eq!(tone, NoticeTone::Success);
        assert!(text.contains("42") && text.contains("acme/tool"));
        let mut partial = report(3);
        partial.failures = vec![
            CatalogSourceFailure {
                index: 0,
                reason: CatalogSourceFailureReason::Address,
            },
            CatalogSourceFailure {
                index: 1,
                reason: CatalogSourceFailureReason::Manifest,
            },
            CatalogSourceFailure {
                index: 2,
                reason: CatalogSourceFailureReason::License,
            },
        ];
        let (text, tone) = sync_notice(locale, true, Ok(partial.clone()));
        let primary = t(locale, "settings.catalog_failure_primary");
        let row = |index| t_args(locale, "settings.catalog_failure_row", &[("index", index)]);
        assert_eq!(tone, NoticeTone::Warning);
        assert!(text.starts_with(t(locale, "settings.catalog_saved")));
        assert!(text.contains("42") && text.contains('3') && text.contains("acme/tool"));
        for (source, reason) in [
            (primary.to_owned(), "settings.catalog_failure_address"),
            (row("1"), "settings.catalog_failure_manifest"),
            (row("2"), "settings.catalog_failure_license"),
        ] {
            assert!(text.contains(&format!("{source}: {}", t(locale, reason))));
        }
        partial.all_failed = true;
        let (text, tone) = sync_notice(locale, false, Ok(partial));
        assert_eq!(tone, NoticeTone::Error);
        assert!(text.starts_with(t(locale, "settings.catalog_sync_failed")));
        assert!(text.contains(primary) && text.contains(&row("2")));
        let (text, tone) = sync_notice(locale, true, Err(yezi_core::AppError::new("private-url")));
        assert_eq!(tone, NoticeTone::Error);
        assert!(text.starts_with(t(locale, "settings.catalog_saved")));
        assert!(!text.contains("private-url"));
    }
}

#[test]
fn empty_sources_are_distinct_from_an_unreadable_list() {
    let mut map = std::collections::HashMap::new();
    for value in ["invalid", "null", "[false]"] {
        map.insert("catalog_source_urls".to_owned(), value.to_owned());
        assert!(AppSettings::from_persisted(&map)
            .catalog_source_urls
            .is_none());
    }
    map.insert("catalog_source_urls".to_owned(), "[]".to_owned());
    assert_eq!(
        AppSettings::from_persisted(&map).catalog_source_urls,
        Some(vec![])
    );
    assert_eq!(
        invalid_sources(&[String::new()]),
        Some("settings.catalog_blank")
    );
    assert_eq!(
        invalid_sources(&[A.into(), A.into()]),
        Some("settings.catalog_duplicate")
    );
}

fn open_section(
    cx: &mut gpui::TestAppContext,
    sources: Option<&str>,
) -> (
    tempfile::TempDir,
    Arc<CoreRuntime>,
    Entity<NetworkAccountSection>,
    VisualTestContext,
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
    if let Some(raw) = sources {
        core.state
            .db()
            .unwrap()
            .set_setting("catalog_source_urls", raw)
            .unwrap();
    }
    let (section, handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            let store = AppStore::init(cx);

            let row = cx.new(|cx| NetworkAccountSection::new(store, window, cx));

            (row.clone(), Root::new(row, window, cx))
        });
    let v = VisualTestContext::from_window(handle.into(), cx);
    v.simulate_resize(size(px(1100.), px(900.)));
    let store = cx.read(|cx| section.read(cx).app_store.clone());
    wait_until(cx, |cx| store.read(cx).is_startup_loaded());
    (dir, core, section, v)
}

#[gpui::test]
fn edit_confirm_cancel_and_remove_with_delayed_sync(cx: &mut gpui::TestAppContext) {
    let (_dir, core, section, mut v) = open_section(cx, None);
    let store = cx.read(|cx| section.read(cx).app_store.clone());
    let persisted = || core.settings().get_settings().unwrap()["catalog_source_urls"].clone();
    let refresh = Rc::new(Cell::new(0));
    let _events = cx.update(|cx| {
        let refresh = refresh.clone();
        cx.subscribe(&store, move |_, ev: &AppEvent, _| {
            if matches!(ev, AppEvent::CatalogSynced) {
                refresh.set(refresh.get() + 1);
            }
        })
    });
    let draft = || cx.read(|cx| section.read(cx).catalog.draft(cx));
    let set = |v: &mut VisualTestContext, index: usize, value: &str| {
        v.update(|window, cx| {
            let input = section.read(cx).catalog.rows[index].input.clone();
            input.update(cx, |state, cx| {
                state.set_value(value.to_owned(), window, cx);
                cx.emit(InputEvent::Change);
            });
        });
        draw(v);
    };
    let wait_for_sync = || wait_until(cx, |cx| !store.read(cx).library.catalog_syncing);
    let notice = || {
        cx.read(|cx| {
            section
                .read(cx)
                .catalog_notice
                .read(cx)
                .feedback()
                .map(|f| f.tone)
        })
    };
    draw(&mut v);
    assert!(v.debug_bounds("settings-add-source").is_none());
    click(&mut v, "settings-catalog-advanced-toggle");
    assert!(draft().is_empty());
    click(&mut v, "settings-add-source");
    set(&mut v, 0, "ftp://bad.example.org");
    click(&mut v, "settings-save-catalog-source");
    click(&mut v, "settings-save-catalog-source");
    assert_eq!(notice(), Some(NoticeTone::Error));
    assert_eq!(persisted(), "[]");
    assert_eq!(refresh.get(), 0);
    assert!(!cx.read(|cx| store.read(cx).library.catalog_syncing));

    set(&mut v, 0, A);
    click(&mut v, "settings-add-source");
    set(&mut v, 1, C);
    click(&mut v, "settings-save-catalog-source");
    assert!(cx.read(|cx| section.read(cx).catalog.confirmation.is_some()));
    set(&mut v, 1, B);
    assert!(cx.read(|cx| section.read(cx).catalog.confirmation.is_none()));
    click(&mut v, "settings-save-catalog-source");
    assert_eq!(persisted(), "[]");
    assert_eq!(draft(), [A, B]);
    let (send, recv) = tokio::sync::oneshot::channel();
    v.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.proxy_input
                .update(cx, |i, cx| i.set_value("mirror.draft", window, cx));
            s.run_catalog_action(CatalogAction::Confirm, window, cx, async move {
                recv.await.unwrap()
            });
        })
    });
    wait_for_sources(cx, &store, &[A, B]);
    assert_eq!(persisted(), serde_json::json!([A, B]).to_string());
    draw(&mut v);
    click(&mut v, "settings-remove-source-0");
    click(&mut v, "settings-add-source");
    click(&mut v, "settings-sync-catalog-btn");
    assert_eq!(draft(), [A, B]);
    send.send(Ok(report(1))).unwrap();
    wait_for_sync();
    assert_eq!(notice(), Some(NoticeTone::Warning));
    assert_eq!(refresh.get(), 1);
    assert_eq!(
        cx.read(|cx| section.read(cx).proxy_input.read(cx).value().to_string()),
        "mirror.draft"
    );

    let formatted = A.replacen("https", "HTTPS", 1);
    set(&mut v, 0, &format!("  {formatted}  "));
    assert_eq!(draft(), [A, B]);
    click(&mut v, "settings-save-catalog-source");
    assert!(!cx.read(|cx| section.read(cx).catalog.confirmation.is_some()));
    click(&mut v, "settings-cancel-catalog-source");
    assert_eq!(
        cx.read(|cx| section.read(cx).catalog.rows[0]
            .input
            .read(cx)
            .value()
            .to_string()),
        A
    );
    set(&mut v, 1, &formatted);
    assert_eq!(draft(), [A, A]);
    click(&mut v, "settings-save-catalog-source");
    assert!(!cx.read(|cx| section.read(cx).catalog.confirmation.is_some()));
    click(&mut v, "settings-cancel-catalog-source");

    set(&mut v, 0, C);
    click(&mut v, "settings-save-catalog-source");
    assert!(cx.read(|cx| section.read(cx).catalog.confirmation.is_some()));
    click(&mut v, "settings-cancel-catalog-source");
    assert_eq!(draft(), [A, B]);
    click(&mut v, "settings-remove-source-0");
    assert_eq!(draft(), [B]);
    v.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.run_catalog_action(CatalogAction::Sync, window, cx, async { Ok(report(0)) });
        })
    });
    wait_for_sync();
    assert_eq!(draft(), [B]);
    assert_eq!(persisted(), serde_json::json!([A, B]).to_string());
    draw(&mut v);
    click(&mut v, "settings-remove-source-0");
    v.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.run_catalog_action(CatalogAction::Save, window, cx, async {
                Err(yezi_core::AppError::new("offline"))
            });
        })
    });
    wait_for_sync();
    assert_eq!(notice(), Some(NoticeTone::Error));
    assert_eq!(refresh.get(), 3);
    assert_eq!(persisted(), "[]");
    assert!(draft().is_empty());

    let (send, recv) = tokio::sync::oneshot::channel();
    v.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.run_catalog_action(CatalogAction::Sync, window, cx, async move {
                recv.await.unwrap()
            });
        })
    });
    core.settings()
        .save_setting("catalog_source_urls", &serde_json::json!([C]).to_string())
        .unwrap();
    store.update(&mut v, |s, cx| {
        s.trigger_app_event(AppEvent::DataImported, cx)
    });
    wait_for_sources(cx, &store, &[C]);
    assert_eq!(draft(), [C]);
    send.send(Ok(report(0))).unwrap();
    wait_for_sync();
    assert_eq!(draft(), [C]);
    assert_eq!(notice(), None);
    assert_eq!(refresh.get(), 4);
}

#[test]
fn normalize_source_only_trims_and_lowercases_supported_schemes() {
    assert_eq!(
        normalize_source("  hTtPs://EXAMPLE.com/Catalog.JSON?Key=Value  "),
        "https://EXAMPLE.com/Catalog.JSON?Key=Value"
    );
    assert_eq!(
        normalize_source("FILE:///Path/Manifest.JSON"),
        "file:///Path/Manifest.JSON"
    );
    assert_eq!(
        normalize_source("FTP://Example.com/X"),
        "FTP://Example.com/X"
    );
    assert_eq!(normalize_source("/Missed/Case.JSON"), "/Missed/Case.JSON");
}

#[gpui::test]
fn only_confirmed_corrupt_state_offers_reset_and_recovery_syncs(cx: &mut gpui::TestAppContext) {
    const BAD: &str = "{broken";
    const RESET: &str = "settings-recover-catalog-sources";
    let (_dir, core, section, mut v) = open_section(cx, Some(BAD));
    let store = cx.read(|cx| section.read(cx).app_store.clone());
    let persisted = || core.settings().get_settings().unwrap()["catalog_source_urls"].clone();
    draw(&mut v);
    assert!(v.debug_bounds(RESET).is_none());
    click(&mut v, "settings-catalog-advanced-toggle");
    assert!(v.debug_bounds(RESET).is_some());
    assert!(v.debug_bounds("settings-add-source").is_none());

    store.update(cx, |store, cx| {
        store.library.settings.catalog_sources_invalid = false;
        cx.notify();
    });
    draw(&mut v);
    assert!(v.debug_bounds(RESET).is_none());
    v.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.run_catalog_action(CatalogAction::Recover, window, cx, async {
                panic!("unavailable list cannot sync via reset")
            });
        });
    });
    assert!(!cx.read(|cx| store.read(cx).library.catalog_syncing));
    assert_eq!(
        core.state
            .db()
            .unwrap()
            .get_setting("catalog_source_urls")
            .unwrap()
            .as_deref(),
        Some(BAD)
    );

    store.update(cx, |store, cx| {
        store.trigger_app_event(AppEvent::DataImported, cx)
    });
    wait_until(cx, |cx| {
        store.read(cx).library.settings.catalog_sources_invalid
    });
    draw(&mut v);
    assert!(v.debug_bounds(RESET).is_some());
    let (send, recv) = tokio::sync::oneshot::channel();
    let (started, mut syncing) = tokio::sync::oneshot::channel();
    v.update(|window, cx| {
        section.update(cx, |s, cx| {
            s.run_catalog_action(CatalogAction::Recover, window, cx, async move {
                started.send(()).unwrap();
                recv.await.unwrap()
            });
        });
    });
    // Recovery must commit before the sync future is polled.
    wait_until(cx, |_| syncing.try_recv().is_ok());
    assert_eq!(persisted(), "[]");
    assert_eq!(
        core.state
            .db()
            .unwrap()
            .get_setting("catalog_source_urls_recovery")
            .unwrap()
            .as_deref(),
        Some(BAD)
    );
    assert!(cx.read(|cx| store.read(cx).library.catalog_syncing));
    send.send(Ok(report(0))).unwrap();
    wait_until(cx, |cx| !store.read(cx).library.catalog_syncing);
    draw(&mut v);
    assert!(v.debug_bounds(RESET).is_none());
    assert!(v.debug_bounds("settings-add-source").is_some());
}
