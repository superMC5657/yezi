use super::*;
use crate::test_support::wait_until;
use gpui::TestAppContext;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::Duration;
use yezi_core::db::Database;
use yezi_core::events::UpdateCheckFinished;

fn occupy_db(core: &Arc<CoreRuntime>) -> (mpsc::Sender<()>, std::thread::JoinHandle<bool>) {
    let core = Arc::clone(core);
    let (started, ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _db = core.state.db().unwrap();
        started.send(()).unwrap();
        // The watchdog keeps a reintroduced synchronous call from hanging the suite.
        wait.recv_timeout(Duration::from_millis(1500)).is_ok()
    });
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    (release, holder)
}

fn setup(
    cx: &mut TestAppContext,
    dir: &std::path::Path,
    seed: impl FnOnce(&Database),
) -> (Arc<CoreRuntime>, Entity<AppStore>) {
    cx.executor().allow_parking();
    let (tokio, core) = crate::stores::tests::make_test_core(dir);
    seed(&core.state.db().unwrap());
    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, Arc::clone(&core), tokio);
        crate::theme::init(cx);
        cx.new(|cx| AppStore::new(cx))
    });
    (core, store)
}

#[gpui::test]
fn settings_are_optimistic_and_latest_failure_rolls_back_to_the_committed_value(
    cx: &mut TestAppContext,
) {
    use crate::theme::ThemePreference::{Dark, Light, System};
    let dir = tempfile::tempdir().unwrap();
    let (core, store) = setup(cx, dir.path(), |db| {
        db.set_setting("theme", "dark").unwrap();
        db.exec_write(
            "CREATE TRIGGER reject_system_theme BEFORE UPDATE ON user_settings
             WHEN NEW.key = 'theme' AND NEW.value = 'system'
             BEGIN SELECT RAISE(ABORT, 'fixture refused system theme'); END",
            [],
        )
        .unwrap();
    });

    let (release, holder) = occupy_db(&core);
    let heartbeat = Rc::new(Cell::new(false));
    let tick = heartbeat.clone();
    cx.update(|cx| {
        cx.spawn(async move |_| tick.set(true)).detach();
        store.update(cx, |store, cx| {
            store.save_setting("theme", "light", None, cx).unwrap();
            assert_eq!(YeziTheme::global(cx).preference, Light);
            store.save_setting("theme", "system", None, cx).unwrap();
            assert_eq!(YeziTheme::global(cx).preference, System);
        });
    });
    cx.run_until_parked();
    assert!(
        heartbeat.get(),
        "independent foreground task did not run while SQLite was held"
    );
    release.send(()).unwrap();
    assert!(
        holder.join().unwrap(),
        "a foreground call waited for SQLite"
    );
    wait_until(cx, |cx| store.read(cx).pending_settings.is_empty());
    cx.read(|cx| {
        assert_eq!(YeziTheme::global(cx).preference, Light);
        let toasts = store.read(cx).toast_store().unwrap();
        assert!(toasts
            .read(cx)
            .toasts()
            .iter()
            .any(|toast| toast.text.contains("refused system")));
    });
    let reopened = Database::open(dir.path().join("yezi.db")).unwrap();
    assert_eq!(
        reopened.get_setting("theme").unwrap().as_deref(),
        Some("light")
    );

    // A previous failure completing before/after a newer submission cannot undo its optimism.
    cx.update(|cx| {
        store.update(cx, |store, cx| {
            store.save_setting("theme", "system", None, cx).unwrap();
            store.save_setting("theme", "dark", None, cx).unwrap();
            assert_eq!(YeziTheme::global(cx).preference, Dark);
        })
    });
    wait_until(cx, |cx| store.read(cx).pending_settings.is_empty());
    cx.read(|cx| assert_eq!(YeziTheme::global(cx).preference, Dark));
    assert_eq!(
        reopened.get_setting("theme").unwrap().as_deref(),
        Some("dark")
    );
}

#[gpui::test]
fn rapid_platform_changes_persist_in_order_and_revert_only_the_failed_tail(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (core, store) = setup(cx, dir.path(), |db| {
        db.set_ui_pref(UI_PREF_PLATFORM_FILTER_KEY, r#"["windows"]"#)
            .unwrap();
        db.exec_write(
            "CREATE TRIGGER reject_ios_filter BEFORE UPDATE ON ui_prefs
             WHEN NEW.key='ui.filter.platforms' AND NEW.value='[\"ios\"]'
             BEGIN SELECT RAISE(ABORT, 'fixture refused ios'); END",
            [],
        )
        .unwrap();
    });
    let (release, holder) = occupy_db(&core);
    cx.update(|cx| {
        store.update(cx, |store, cx| {
            for id in [PlatformId::Macos, PlatformId::Linux, PlatformId::Ios] {
                store.set_selected_platforms(BTreeSet::from([id]), cx);
                assert_eq!(
                    store.platform_filter.selected_platforms,
                    BTreeSet::from([id])
                );
            }
        })
    });
    release.send(()).unwrap();
    assert!(holder.join().unwrap());
    wait_until(cx, |cx| {
        store.read(cx).platform_filter.selected_platforms == BTreeSet::from([PlatformId::Linux])
    });
    let reopened = Database::open(dir.path().join("yezi.db")).unwrap();
    assert_eq!(
        reopened
            .get_ui_pref(UI_PREF_PLATFORM_FILTER_KEY)
            .unwrap()
            .as_deref(),
        Some(r#"["linux"]"#)
    );
}

#[gpui::test]
fn cached_update_finish_yields_to_ui_and_a_late_read_cannot_overwrite_a_live_result(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let (core, store) = setup(cx, dir.path(), |db| {
        let mut app = crate::stores::tests::make_installed("acme/cached", "portable_zip");
        let path = dir.path().join("installed");
        std::fs::write(&path, "fixture").unwrap();
        app.install_path = path.to_string_lossy().into_owned();
        db.save_installed_app(&app).unwrap();
        db.save_update_check(&yezi_core::db::UpdateCheckRow {
            build_changed: None,
            published_at: None,
            app_id: app.app_id,
            app_name: app.app_name,
            installed_version: "v1.0.0".into(),
            latest_version: "v2.0.0".into(),
            has_update: true,
            changelog: String::new(),
            icon: None,
            icon_bg: None,
            checked_at: 1,
        })
        .unwrap();
    });
    let done = CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
        total_checked: 1,
        total_found: 1,
    });
    let (release, holder) = occupy_db(&core);
    let heartbeat = Rc::new(Cell::new(false));
    let tick = heartbeat.clone();
    cx.update(|cx| {
        cx.spawn(async move |_| tick.set(true)).detach();
        store.update(cx, |store, cx| {
            store.library.is_checking_updates = true;
            store.handle_core_event(&done, cx);
            assert!(!store.library.is_checking_updates);
            assert!(store.library.updates.is_empty());
        });
    });
    cx.run_until_parked();
    assert!(heartbeat.get());
    release.send(()).unwrap();
    assert!(holder.join().unwrap());
    wait_until(cx, |cx| {
        store
            .read(cx)
            .library
            .updates
            .iter()
            .any(|item| item.app_id == "acme/cached")
    });

    crate::frame_trace::enable_for_test();
    let (release, holder) = occupy_db(&core);
    cx.update(|cx| {
        store.update(cx, |store, cx| {
            store.handle_core_event(&done, cx);
            store.handle_core_event(
                &CoreEvent::UpdateItemFound(crate::stores::tests::make_update("acme/live")),
                cx,
            );
        })
    });
    release.send(()).unwrap();
    assert!(holder.join().unwrap());
    wait_until(cx, |_| crate::frame_trace::value("wake.core_result") > 0);
    cx.read(|cx| {
        assert!(store
            .read(cx)
            .library
            .updates
            .iter()
            .any(|item| item.app_id == "acme/live"))
    });
}

#[gpui::test]
fn accepted_setting_write_survives_dropping_its_gpui_entity(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (core, store) = setup(cx, dir.path(), |db| {
        db.set_setting("theme", "dark").unwrap();
    });
    let (release, holder) = occupy_db(&core);
    cx.update(|cx| {
        store.update(cx, |store, cx| {
            store.save_setting("theme", "light", None, cx).unwrap()
        })
    });
    drop(store);
    cx.run_until_parked();
    release.send(()).unwrap();
    assert!(holder.join().unwrap());
    cx.read(|cx| {
        let global = YeziGlobal::global(cx);
        global.writes.flush(&global.tokio);
    });
    let reopened = Database::open(dir.path().join("yezi.db")).unwrap();
    assert_eq!(
        reopened.get_setting("theme").unwrap().as_deref(),
        Some("light")
    );
}
