use super::*;
use crate::{components::AppCard, frame_trace};

#[gpui::test]
fn move_in_keeps_confirmed_aliases_on_failure_and_replaces_them_on_refresh(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let remote = "https://example.com/chosen.png";
    let icons = core.state.icons_dir();
    std::fs::create_dir_all(&icons).unwrap();
    std::fs::write(
        icons.join("chosen.png"),
        include_bytes!("../../../../../assets/brand/icons/32x32.png"),
    )
    .unwrap();
    core.state
        .db()
        .unwrap()
        .upsert_icon_cycle(&yezi_core::db::AppIconCycle {
            app_id: "acme/tool".into(),
            owner: "acme".into(),
            repo: "tool".into(),
            level: 2,
            l2_url: remote.into(),
            selected_url: remote.into(),
            cache_file: "chosen.png".into(),
            ..Default::default()
        })
        .unwrap();
    let custom = core.custom();
    let existing = make_custom_entry("other-owner/tool", "draft", false, &[]);
    custom.save_custom_app(existing.item.clone()).unwrap();
    let store = cx.update(|cx| {
        Locale::init(cx, Locale::EnUs);
        let store = AppStore::init(cx);
        YeziGlobal::init(cx, core, tokio);
        store
    });
    let target = make_summary("ACME/Tool", &["windows"]);
    let alias = make_summary("acme/alias", &[]);
    let mut draft = make_custom_entry("acme/legacy", "draft", false, &[]);
    draft.item.repo = "Alias".into();
    store.update(cx, |s, cx| {
        s.library.set_custom_app_entries(vec![draft]);
        let mut invalid = target.clone();
        invalid.core.owner = "other-owner".into();
        s.move_in_to_draft(invalid, cx);
        let state = s.app_card_state(&target);
        assert!(state.is_custom_existing && state.is_moving_in);
    });
    wait_until(cx, |cx| {
        !store.read(cx).app_card_state(&target).is_moving_in
    });
    let drafts = custom.list_custom_apps(true).unwrap();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0].id, existing.id);
    assert_eq!(drafts[0].item.description, existing.item.description);
    store.update(cx, |s, cx| {
        assert!(!s.app_card_state(&target).is_custom_existing);
        assert!(s.app_card_state(&alias).is_custom_existing);
        assert!(
            !s.app_card_state(&make_summary("gitlab:acme/alias", &[]))
                .is_custom_existing
        );
        s.move_in_to_draft(target.clone(), cx);
        assert!(s.app_card_state(&target).is_moving_in);
    });
    wait_until(cx, |cx| {
        !store.read(cx).app_card_state(&target).is_moving_in
    });
    store.update(cx, |s, _| {
        assert!(s.app_card_state(&target).is_custom_existing);
        assert!(!s.app_card_state(&alias).is_custom_existing);
        let saved = &s
            .library
            .custom_app_entries
            .as_ref()
            .unwrap()
            .iter()
            .find(|entry| entry.id == "acme/tool")
            .unwrap()
            .item;
        assert_eq!(saved.icon, remote);
        assert_eq!(saved.identifiers["windows"], ["Tool.exe", "tool.exe"]);
        for (status, archived, in_library) in [
            ("draft", false, false),
            ("collected", false, true),
            ("local_collected", false, true),
            ("submitted", false, true),
            ("submitted", true, false),
        ] {
            s.library.set_custom_app_entries(vec![make_custom_entry(
                "acme/tool",
                status,
                archived,
                &[],
            )]);
            assert!(s.app_card_state(&target).is_custom_existing);
            assert_eq!(s.library.is_custom_or_moved_in("acme/tool"), !archived);
            assert_eq!(s.library.is_local_library_key("acme/tool"), in_library);
        }
        s.library.note_optimistic_move_in("acme/alias");
        s.library.set_custom_app_entries(vec![]);
        assert!(!s.app_card_state(&target).is_custom_existing);
        let cleared = s.app_card_state(&alias);
        assert!(!cleared.is_custom_existing && !cleared.is_moving_in);
    });
    // Stale picker: moving the same cached trend again cannot overwrite the draft.
    let mut duplicate = target.clone();
    duplicate.core.name = "Duplicate".into();
    store.update(cx, |s, cx| s.move_in_to_draft(duplicate, cx));
    wait_until(cx, |cx| {
        !store.read(cx).app_card_state(&target).is_moving_in
    });
    let rows = custom.list_custom_apps(true).unwrap();
    assert_eq!(rows.len(), 2);
    assert_ne!(
        rows.iter().find(|e| e.id == "acme/tool").unwrap().item.name,
        "Duplicate"
    );
    cx.read(|cx| {
        let toast = store.read(cx).toast_store().unwrap();
        let receipt = toast.read(cx).current().unwrap();
        assert_eq!(receipt.tone, NoticeTone::Warning);
        assert_eq!(receipt.text.as_ref(), "ID already exists: acme/tool");
    });
}

#[gpui::test]
fn card_install_status_tracks_replacement_removal_and_reinstall(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (tokio, core) = make_test_core(dir.path());
    let (store, target, other, cli) = cx.update(|cx| {
        Locale::init(cx, Locale::EnUs);
        let store = AppStore::init(cx);
        YeziGlobal::init(cx, core, tokio);
        let (target, other, cli) = store.update(cx, |s, cx| {
            let target = make_summary("ACME/Tool", &["windows"]);
            assert_eq!(s.app_card_state(&target).install_status.is_managed, None);

            let mut cli = make_installed("Acme/tool", "npm");
            cli.install_path.clear();
            let mut desktop = make_installed("acme/tool", "portable");
            desktop.install_path.clear();
            let other = make_installed("gitlab:acme/tool", "portable");
            for apps in [
                vec![cli.clone(), desktop.clone()],
                vec![desktop, other.clone()],
                vec![cli.clone(), other.clone()],
            ] {
                s.library.set_installed_apps(apps.clone());
                for raw in [
                    "Acme/TOOL",
                    "https://github.com/acme/tool",
                    "gitlab:Acme/tool",
                    "acme/missing",
                ] {
                    let installed = apps.iter().any(|app| {
                        app.app_id == raw
                            || canonical_lookup_id(&app.app_id) == canonical_lookup_id(raw)
                    });
                    let launch = selectors::can_launch_installed(&apps, raw);
                    let state = s.app_card_state(&make_summary(raw, &[])).install_status;
                    assert_eq!(
                        (state.is_installed, state.is_managed, state.can_launch),
                        (installed, Some(installed), launch),
                        "{raw}"
                    );
                }
            }

            s.unmanage_app("acme/tool", cx);
            (target, other, cli)
        });
        (store, target, other, cli)
    });
    crate::test_support::wait_until(cx, |cx| {
        store
            .read(cx)
            .app_card_state(&target)
            .install_status
            .is_managed
            == Some(false)
    });
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            assert_eq!(
                s.app_card_state(&target).install_status.is_managed,
                Some(false)
            );
            assert!(s.can_launch_app("gitlab:acme/tool"));
            s.library.set_installed_apps(vec![other, cli]);
            assert!(s.app_card_state(&target).install_status.can_launch);
            s.library.uninstalling_app_ids.insert("acme/tool".into());
            s.downloads.apply_progress(
                &DownloadProgressPayload {
                    attempt_id: None,
                    task_id: "acme/tool".into(),
                    downloaded_bytes: 1,
                    total_bytes: 4,
                    speed_bytes_per_sec: 1,
                    state: yezi_core::models::DownloadState::Downloading,
                    message: None,
                    file_name: None,
                },
                DownloadTaskMeta::default(),
            );
            let status = s.app_card_state(&target).install_status;
            assert!(status.is_uninstalling && status.is_installing);
            assert_eq!(status.download_progress_pct, Some(25));
            s.library.set_installed_apps(vec![]);
            assert_eq!(
                s.app_card_state(&target).install_status.is_managed,
                Some(false)
            );
        });
    });
}

#[gpui::test]
fn rebinding_a_thousand_cards_reuses_library_snapshots(cx: &mut TestAppContext) {
    let apps: Vec<_> = (0..1_000)
        .map(|i| make_summary(&format!("acme/app{i}"), &["windows"]))
        .collect();
    cx.update(|cx| {
        let store = AppStore::init(cx);
        store.update(cx, |s, _| {
            s.library.set_installed_apps(
                apps[..20]
                    .iter()
                    .map(|app| make_installed(&app.core.id, "portable"))
                    .collect(),
            );
            s.library.set_custom_app_entries(vec![make_custom_entry(
                "acme/app999",
                "collected",
                false,
                &["windows"],
            )]);
        });
        let bind = || {
            for (i, app) in apps.iter().enumerate() {
                std::hint::black_box(
                    AppCard::new(i, app.clone()).bind_app_store(store.clone(), cx),
                );
            }
        };
        bind();
        frame_trace::enable_for_test();
        bind();
        assert_eq!(frame_trace::value("derive.card"), 1_000);
        assert_eq!(
            (
                frame_trace::value("build.installed"),
                frame_trace::value("build.collected")
            ),
            (0, 0)
        );
    });
}
