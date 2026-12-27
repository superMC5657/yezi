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
fn recovery_finish_allows_the_catalog_read_to_complete_without_an_update_snapshot(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let id = "acme/recovered";
    let (core, store) = setup(cx, dir.path(), |db| {
        db.save_installed_app(&crate::stores::tests::make_installed(id, "portable_zip"))
            .unwrap();
        db.save_update_check(&yezi_core::db::UpdateCheckRow {
            item: crate::stores::tests::make_update(id).into(),
            build_changed: None,
            published_at: None,
            has_update: true,
            checked_at: 1,
        })
        .unwrap();
    });
    let (release, holder) = occupy_db(&core);
    store.update(cx, |s, cx| {
        s.library.is_checking_updates = true;
        // A failed snapshot leaves catalog invalidation responsible for the read.
        s.handle_pumped_event(&CoreEvent::CatalogSynced, false, cx);
        s.handle_pumped_event(
            &CoreEvent::UpdateCheckFinished(UpdateCheckFinished {
                total_checked: 1,
                total_found: 1,
            }),
            true,
            cx,
        );
        assert!(!s.library.is_checking_updates);
        assert!(s.library.updates.is_empty());
    });
    release.send(()).unwrap();
    assert!(holder.join().unwrap());
    wait_until(cx, |cx| {
        store
            .read(cx)
            .library
            .updates
            .iter()
            .any(|row| row.app_id == id)
    });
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
            item: yezi_core::models::UpdateItem {
                release_target: None,
                app_id: app.app_id,
                app_name: app.app_name,
                current_version: "v1.0.0".into(),
                latest_version: "v2.0.0".into(),
                changelog: String::new(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            build_changed: None,
            published_at: None,
            has_update: true,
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
                &CoreEvent::UpdateItemFound(Arc::new(crate::stores::tests::make_update(
                    "acme/live",
                ))),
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

#[gpui::test]
fn watched_store_checks_locally_then_retries_manual_failures_without_overlap(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let id = "acme/watched";
    let (core, store) = setup(cx, dir.path(), |db| {
        let app = crate::stores::tests::make_installed(id, "portable_zip");
        db.save_installed_app(&app).unwrap();
        db.save_update_check(&yezi_core::db::UpdateCheckRow {
            item: yezi_core::models::UpdateItem {
                release_target: None,
                app_id: id.into(),
                app_name: id.into(),
                current_version: app.version,
                latest_version: "v2.0.0".into(),
                changelog: String::new(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            has_update: true,
            build_changed: None,
            published_at: Some(4_070_908_800),
            checked_at: 1,
        })
        .unwrap();
        db.watch_app(id, false).unwrap();
    });
    // 无效请求头在 HTTP 发送前失败，只有本地路径能生成提醒。
    *core.state.github_token.lock().unwrap() = Some("invalid\nfixture".into());
    let (release, holder) = occupy_db(&core);
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.library.watched_ids.insert(id.into());
            s.sync_watched_tab(true, cx);
            assert!(s.checking_watched());
            s.check_watched_manually(cx);
        })
    });
    cx.run_until_parked();
    release.send(()).unwrap();
    assert!(holder.join().unwrap());
    wait_until(cx, |cx| !store.read(cx).checking_watched());
    cx.read(|cx| {
        let s = store.read(cx);
        assert_eq!(s.library.watch_notifications[0].version, "v2.0.0");
        assert!(s.toast_store().unwrap().read(cx).toasts().is_empty());
    });
    for _ in 0..2 {
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                s.check_watched_manually(cx);
                assert!(s.checking_watched());
            })
        });
        wait_until(cx, |cx| !store.read(cx).checking_watched());
        cx.read(|cx| {
            let s = store.read(cx);
            assert_eq!(s.library.watch_notifications.len(), 1);
            assert!(s
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .iter()
                .any(|t| t.text.contains("未能取得任何远端版本")));
        });
    }
}

#[gpui::test]
fn incomplete_update_checks_show_a_warning_with_the_unconfirmed_count(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_core, store) = setup(cx, dir.path(), |_| {});
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            let report = yezi_core::services::CheckReport::<SharedUpdateItem> {
                items: vec![
                    crate::stores::tests::make_update("acme/retained").into(),
                    crate::stores::tests::make_update("acme/fresh").into(),
                ],
                unconfirmed: 2,
                rate_limited: true,
            };
            assert!(s.apply_update_report(report, None, cx));
            assert_eq!(s.library.updates.len(), 2);
            assert_eq!(s.library.updates[0].app_id, "acme/retained");
            let toasts = s.toast_store().unwrap();
            assert!(toasts
                .read(cx)
                .toasts()
                .iter()
                .any(|t| t.text.contains("GitHub") && t.text.contains('2')));
            let report = yezi_core::services::CheckReport::<SharedUpdateItem> {
                items: vec![],
                unconfirmed: 0,
                rate_limited: false,
            };
            assert!(!s.warn_incomplete_check(&report, cx));
        })
    });
}

#[gpui::test]
fn clearing_skip_restores_same_release_rebuild_after_rest_renewal(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let id = "acme/rebuilt";
    let (_core, store) = setup(cx, dir.path(), |db| {
        let mut app = crate::stores::tests::make_installed(id, "deb");
        app.asset_name = "tool.deb".into();
        app.asset_sha256 = "b".repeat(64);
        db.save_installed_app(&app).unwrap();
        db.exec_write("INSERT INTO receipt_bindings SELECT app_id,installation_id,generation FROM installation_instances WHERE app_id=?1",[id]).unwrap();
        let snapshot = serde_json::json!({"release":app.version,"asset":app.asset_name,"digest":app.asset_sha256,"archive_observed":true});
        db.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status)
                        SELECT 'test-deb',app_id,installation_id,generation,'deb_install',?2,'deb_done' FROM installation_instances WHERE app_id=?1",[id,&snapshot.to_string()]).unwrap();
        db.set_skip_version(id, Some("1.0.0")).unwrap();
        db.save_update_check(&yezi_core::db::UpdateCheckRow {
            item: yezi_core::models::UpdateItem {
                release_target: None,
                app_id: id.into(),
                app_name: id.into(),
                current_version: app.version.clone(),
                latest_version: app.version,
                changelog: "rebuilt".into(),
                icon: None,
                icon_bg: None,
            }
            .into(),
            has_update: false,
            build_changed: Some(true),
            published_at: None,
            checked_at: 1,
        })
        .unwrap();
        let url = "https://api.github.com/repos/Acme/Rebuilt/releases/latest";
        let raw = serde_json::json!({"tag_name":"v1.0.0","assets":[{"name":"tool.deb","digest":format!("sha256:{}","a".repeat(64))}]});
        db.save_etag(url, "rest", &raw.to_string(), 2).unwrap();
        db.touch_etag(url, 3).unwrap();
    });
    cx.update(|cx| store.update(cx, |s, cx| s.set_app_skip_version(id, None, true, cx)));
    wait_until(cx, |cx| store.read(cx).library.updates.len() == 1);
    cx.read(|cx| {
        let item = &store.read(cx).library.updates[0];
        assert_eq!(item.current_version, item.latest_version);
        assert_eq!(item.changelog, "rebuilt");
    });
}

#[gpui::test]
fn withdrawn_release_does_not_restore_watch_notifications_when_opening_tab(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let id = "acme/withdrawn";
    let (core, store) = setup(cx, dir.path(), |db| {
        db.watch_app(id, false).unwrap();
        db.set_watch_notified(id, "build-a", 1).unwrap();
        db.confirm_release(id, &Default::default(), 2).unwrap();
    });
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.library.watched_ids.insert(id.into());
            s.sync_watched_tab(true, cx);
            assert!(s.checking_watched());
        })
    });
    wait_until(cx, |cx| !store.read(cx).checking_watched());
    cx.read(|cx| assert!(store.read(cx).library.watch_notifications.is_empty()));
    assert_eq!(
        core.state
            .db()
            .unwrap()
            .get_watch_last_notified_at(id)
            .unwrap(),
        Some(1)
    );
}

#[gpui::test]
fn unfreeze_recomputes_from_release_without_an_update_row(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let id = "acme/shared";
    let (_core, store) = setup(cx, dir.path(), |db| {
        db.save_installed_app(&crate::stores::tests::make_installed(id, "portable_zip"))
            .unwrap();
        db.set_frozen_status(id, true).unwrap();
        db.confirm_release(
            id,
            &yezi_core::db::release_evidence::ReleaseEvidence {
                tag: Some("v2.0.0".into()),
                ..Default::default()
            },
            1,
        )
        .unwrap();
        assert!(db.get_cached_updates().unwrap().is_empty());
    });
    cx.update(|cx| store.update(cx, |s, cx| s.set_app_frozen(id, false, true, cx)));
    wait_until(cx, |cx| store.read(cx).library.updates.len() == 1);
    cx.read(|cx| assert_eq!(store.read(cx).library.updates[0].latest_version, "v2.0.0"));
}

#[gpui::test]
fn restoring_a_withdrawn_read_item_cannot_recreate_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let id = "acme/gone";
    let (core, store) = setup(cx, dir.path(), |db| {
        db.watch_app(id, false).unwrap();
        db.set_watch_notified(id, "v2", 1).unwrap();
        db.dismiss_watch_notification(id).unwrap();
    });
    let old = core.social().get_dismissed_watch_notifications().unwrap();
    core.state
        .db()
        .unwrap()
        .confirm_release(id, &Default::default(), 2)
        .unwrap();
    assert!(!core.social().restore_watch_notification(id).unwrap());
    let target = core
        .social()
        .get_watch_notifications()
        .unwrap()
        .into_iter()
        .find(|r| r.app_id == id);
    cx.update(|cx| {
        store.update(cx, |s, _| {
            s.library.dismissed_watches = old;
            s.watch_alert_restored(id, target);
            assert!(s.library.watch_notifications.is_empty());
        })
    });
}

#[gpui::test]
fn session_change_drops_stale_notifications_and_reloads_public_rows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_core, store) = setup(cx, dir.path(), |db| {
        db.watch_app("acme/public", false).unwrap();
        db.set_watch_notified("acme/public", "v1", 1).unwrap();
    });
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.library.push_watch_notification(WatchUpdatedPayload {
                app_id: "acme/private".into(),
                version: "v2".into(),
            });
            let old = s.watch_snapshot_revision();
            s.reload_session_notifications(cx);
            assert_ne!(old, s.watch_snapshot_revision());
            assert!(s.library.watch_notifications.is_empty());
        })
    });
    wait_until(cx, |cx| {
        store.read(cx).library.watch_notifications.len() == 1
    });
    cx.read(|cx| {
        assert_eq!(
            store.read(cx).library.watch_notifications[0].app_id,
            "acme/public"
        )
    });
}
