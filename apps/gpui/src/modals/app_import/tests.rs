use super::*;
use gpui::{AppContext as _, TestAppContext, VisualTestContext};
use gpui_component::Root;
use yezi_core::scanner::ScannedRawApp;

#[path = "../../../../../tests/fixtures/desktop_scan.rs"]
mod desktop_scan;

#[gpui::test]
fn desktop_startup_restores_cancellable_download_and_searches_and_scans_offline(
    cx: &mut TestAppContext,
) {
    use crate::test_support::wait_until;
    use desktop_scan::ID;

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let (runtime, core) = crate::test_support::make_test_core(dir.path());
    let _scan = desktop_scan::portable_app(&core);
    let (guard, cancelled) = core.state.downloads.register(ID);

    let store = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, core.clone(), runtime.clone());
        crate::theme::init(cx);
        AppStore::init(cx)
    });
    wait_until(cx, |cx| store.read(cx).is_startup_loaded());
    store.update(cx, |s, cx| {
        assert!(!*cancelled.borrow());
        s.cancel_download(ID, cx);
        assert!(*cancelled.borrow());
    });
    drop(guard);
    // A repository link finds the same catalog entry as its name.
    for query in ["LocalSend".into(), format!("https://github.com/{ID}")] {
        store.update(cx, |s, cx| s.submit_catalog_search(query, cx));
        wait_until(cx, |cx| !store.read(cx).search.is_searching_local);
        cx.read(|cx| {
            let rows = &store.read(cx).catalog.search_local_apps;
            assert!(rows.iter().any(|row| row.core.id == ID));
        });
    }
    let modal = cx.update(|cx| cx.new(|cx| AppImportModal::new(store, cx)));
    wait_until(cx, |cx| !modal.read(cx).is_loading);
    cx.read(|cx| {
        let modal = modal.read(cx);
        assert_eq!(modal.error, None);
        assert_eq!(modal.matches.len(), 1);
        assert_eq!(modal.matches[0].catalog_id, ID);
        assert_eq!(
            modal.matches[0].scanned.source_kind,
            Some(SourceKind::PortableDir)
        );
    });
    assert!(core.finish_after_ui_exit());
}

fn sample_candidate(
    kind: SourceKind,
    confidence: f32,
    pkg: Option<&str>,
    exe: Option<&str>,
    loc: Option<&str>,
) -> MatchedSourceCandidate {
    MatchedSourceCandidate {
        deb_entry_choice: None,
        scanned: ScannedRawApp {
            display_name: "Demo App".to_string(),
            display_version: "1.2.3".to_string(),
            publisher: Some("Acme".to_string()),
            install_location: loc.map(str::to_string),
            display_icon: None,
            uninstall_string: None,
            installed_at: Some(1_700_000_000),
            registry_key: None,
            source_kind: Some(kind),
            repository_url: None,
            package_name: pkg.map(str::to_string),
            cli_command: None,
            link_target: None,
            portable_owner: None,
        },
        local_version: "1.2.3".to_string(),
        confidence,
        confidence_tier: ConfidenceTier::from_score(confidence),
        resolved_executable_path: exe.map(str::to_string),
        match_reasons: vec![MatchReason::ExactName, MatchReason::Executable],
    }
}

fn sample_match(
    id: &str,
    confidence: f32,
    primary: MatchedSourceCandidate,
    alternatives: Vec<MatchedSourceCandidate>,
) -> AppMatchResult {
    AppMatchResult {
        deb_entry_choice: primary.deb_entry_choice,
        scanned: primary.scanned,
        catalog_id: id.to_string(),
        name: id.to_string(),
        owner: "acme".to_string(),
        repo: id.to_string(),
        icon: String::new(),
        icon_bg: String::new(),
        description: "desc".to_string(),
        local_version: primary.local_version,
        catalog_version: "1.3.0".to_string(),
        confidence,
        confidence_tier: ConfidenceTier::from_score(confidence),
        resolved_executable_path: primary.resolved_executable_path,
        match_reasons: primary.match_reasons,
        alternative_sources: alternatives,
    }
}

#[test]
fn selected_shared_file_keeps_its_scanned_location_and_source() {
    let path = "C:/mine/demo.exe";
    let shared = sample_candidate(
        SourceKind::SharedDir,
        0.9,
        None,
        Some("C:/else/demo.exe"),
        Some(path),
    );
    let plain = sample_candidate(SourceKind::Registry, 0.9, None, Some("C:/demo.exe"), None);
    let item = sample_match("acme/demo", 0.9, plain, vec![shared]);
    let items = std::slice::from_ref(&item);
    let selected = default_selected_ids(items);
    let sources = HashMap::from([(item.catalog_id.clone(), 1)]);
    let shared = build_import_requests(items, &selected, &sources);
    assert_eq!(shared[0].install_method.as_deref(), Some("shared_dir"));
    assert_eq!(shared[0].install_path.as_deref(), Some(path));
    assert!(shared[0].expected_link_target.is_none());
    let plain = build_import_requests(items, &selected, &HashMap::new());
    assert!(plain[0].install_method.is_none());
}

#[test]
fn only_the_selected_link_carries_its_scanned_target() {
    let link = "C:/bin/demo.exe";
    let target = "C:/releases/1.2.3/demo.exe";
    let mut linked = sample_candidate(SourceKind::SharedDir, 0.9, None, Some(target), Some(link));
    linked.scanned.link_target = Some(target.into());
    let plain = sample_candidate(SourceKind::Registry, 0.9, None, Some("C:/demo.exe"), None);
    let item = sample_match("acme/demo", 0.9, plain, vec![linked]);
    let items = std::slice::from_ref(&item);
    let selected = default_selected_ids(items);
    let ordinary = build_import_requests(items, &selected, &HashMap::new());
    assert!(ordinary[0].expected_link_target.is_none());
    let sources = HashMap::from([(item.catalog_id.clone(), 1)]);
    let linked = build_import_requests(items, &selected, &sources);
    assert_eq!(linked[0].install_path.as_deref(), Some(link));
    assert_eq!(linked[0].expected_link_target.as_deref(), Some(target));
}

#[gpui::test]
fn app_import_defaults_to_high_confidence_and_switches_alternative_sources(
    cx: &mut TestAppContext,
) {
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        crate::modals::init_keybindings(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        AppStore::init(cx)
    });

    let high = sample_match(
        "acme/cli-tool",
        0.85,
        sample_candidate(
            SourceKind::Registry,
            0.85,
            None,
            Some("C:/Program Files/CliTool/cli.exe"),
            Some("C:/Program Files/CliTool"),
        ),
        vec![
            sample_candidate(
                SourceKind::Npm,
                0.72,
                Some("@acme/cli"),
                None,
                Some("C:/Users/me/npm/node_modules/@acme/cli"),
            ),
            sample_candidate(
                SourceKind::PortableDir,
                0.65,
                None,
                Some("D:/Portable/cli.exe"),
                Some("D:/Portable"),
            ),
        ],
    );
    let medium = sample_match(
        "acme/mid-tool",
        0.60,
        sample_candidate(SourceKind::Scoop, 0.60, None, None, Some("C:/scoop/mid")),
        vec![],
    );
    let low = sample_match(
        "acme/low-tool",
        0.48,
        sample_candidate(SourceKind::Shortcut, 0.48, None, None, None),
        vec![],
    );

    let mut modal_entity = None;
    let st = store.clone();
    let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        let m = cx.new(|cx| AppImportModal::new(st, cx));
        modal_entity = Some(m.clone());

        Root::new(m, window, cx)
    });
    let modal = modal_entity.unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);

    vcx.update(|_window, cx| {
        modal.update(cx, |m, cx| {
            m.apply_scan_results(vec![high, medium, low], cx);
            // 默认仅勾选 high 置信度条目（0.85），不自动勾选 medium / low
            assert_eq!(m.selected_ids.len(), 1);
            assert!(m.selected_ids.contains("acme/cli-tool"));

            // 切换至索引 1（Npm 备选来源）并验证生成的 ImportAppRequest
            m.select_source("acme/cli-tool", 1, cx);
            let reqs = build_import_requests(&m.matches, &m.selected_ids, &m.selected_source_by_id);
            assert_eq!(reqs.len(), 1);
            assert_eq!(reqs[0].install_method.as_deref(), Some("npm"));
            assert_eq!(reqs[0].package_name.as_deref(), Some("@acme/cli"));
            assert_eq!(
                reqs[0].install_path.as_deref(),
                Some("C:/Users/me/npm/node_modules/@acme/cli")
            );

            // 切换至索引 2（PortableDir 备选来源）并验证 install_method = portable_zip
            m.select_source("acme/cli-tool", 2, cx);
            let reqs2 =
                build_import_requests(&m.matches, &m.selected_ids, &m.selected_source_by_id);
            assert_eq!(reqs2[0].install_method.as_deref(), Some("portable_zip"));
            assert_eq!(reqs2[0].package_name, None);
            assert_eq!(
                reqs2[0].install_path.as_deref(),
                Some("D:/Portable/cli.exe")
            );
        });
    });
}

#[gpui::test]
fn app_import_requires_explicit_deb_source_and_binds_only_the_selected_program(
    cx: &mut TestAppContext,
) {
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        crate::modals::init_keybindings(cx);
        Locale::init(cx, Locale::EnUs);
        crate::theme::init(cx);
        AppStore::init(cx)
    });
    let modal = cx.update(|cx| cx.new(|cx| AppImportModal::new(store, cx)));
    modal.update(cx, |m, cx| {
        let candidate = |entry: &str| {
            let mut row = sample_candidate(
                SourceKind::Desktop,
                0.95,
                Some("editor:amd64"),
                Some("/usr/bin/editor"),
                None,
            );
            row.deb_entry_choice = Some(entry.into());
            row
        };
        let id = "acme/editor";
        m.apply_scan_results(
            vec![sample_match(
                id,
                0.95,
                candidate("default-entry"),
                vec![candidate("review-entry")],
            )],
            cx,
        );
        assert!(m.selected_ids.is_empty());
        m.toggle_select_all(cx);
        assert!(m.selected_ids.is_empty());
        m.toggle_select(id, cx);
        assert!(m.selected_ids.is_empty());
        m.select_source(id, 100, cx);
        assert_eq!(m.eligible_count(), 0);
        m.select_source(id, 1, cx);
        m.toggle_select(id, cx);
        let requests = build_import_requests(&m.matches, &m.selected_ids, &m.selected_source_by_id);
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.app_id, id);
        assert_eq!(request.install_path.as_deref(), Some("/usr/bin/editor"));
        assert_eq!(request.deb_entry_choice.as_deref(), Some("review-entry"));
        assert_eq!(request.package_name.as_deref(), Some("editor:amd64"));
        assert!(request.install_method.is_none());
        assert!(request.uninstall_command.is_none());
    });
}

#[gpui::test]
fn orca_explicit_gui_and_cli_import_both_keep_the_exact_debian_source(cx: &mut TestAppContext) {
    let expected: Vec<yezi_core::scanner::ImportAppRequest> = serde_json::from_str(include_str!(
        "../../../../../crates/yezi-core/tests/fixtures/048_orca_import_requests.json"
    ))
    .unwrap();
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        crate::modals::init_keybindings(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        AppStore::init(cx)
    });
    let modal = cx.update(|cx| cx.new(|cx| AppImportModal::new(store, cx)));
    modal.update(cx, |m, cx| {
        let gui = &expected[0];
        let cli = &expected[1];
        let reader = &expected[2];
        let candidate = |row: &yezi_core::scanner::ImportAppRequest| {
            let mut choice = sample_candidate(
                SourceKind::Desktop,
                0.95,
                row.package_name.as_deref(),
                row.install_path.as_deref(),
                None,
            );
            choice.scanned.uninstall_string = Some("unverified scanner command".into());
            choice.local_version.clone_from(&row.version);
            choice
        };
        let mut result = sample_match(&gui.app_id, 0.95, candidate(gui), vec![candidate(cli)]);
        result.name.clone_from(&gui.app_name);
        m.apply_scan_results(vec![result], cx);
        m.toggle_select_all(cx);
        assert!(m.selected_ids.is_empty());
        for (index, expected) in [gui, cli].into_iter().enumerate() {
            m.select_source(&expected.app_id, index, cx);
            if !m.selected_ids.contains(&expected.app_id) {
                m.toggle_select(&expected.app_id, cx);
            }
            let requests =
                build_import_requests(&m.matches, &m.selected_ids, &m.selected_source_by_id);
            assert_eq!(requests.len(), 1);
            assert_eq!(
                serde_json::to_value(&requests[0]).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
            assert_ne!(requests[0].install_path, reader.install_path);
        }
    });
}

#[gpui::test]
fn macos_import_sends_the_scanner_verified_bundle_main_entry(cx: &mut TestAppContext) {
    let wire = include_str!(
        "../../../../../crates/yezi-core/tests/fixtures/048_macos_import_request.json"
    );
    let expected: yezi_core::scanner::ImportAppRequest = serde_json::from_str(wire).unwrap();
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        crate::modals::init_keybindings(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        AppStore::init(cx)
    });
    let modal = cx.update(|cx| cx.new(|cx| AppImportModal::new(store, cx)));
    modal.update(cx, |m, cx| {
        let mut bundle = sample_candidate(
            SourceKind::MacosApp,
            0.99,
            None,
            expected.install_path.as_deref(),
            Some("/Applications/My Palette.app"),
        );
        bundle.local_version.clone_from(&expected.version);
        bundle
            .scanned
            .display_icon
            .clone_from(&expected.install_path);
        bundle.scanned.installed_at = expected.installed_at;
        let mut result = sample_match(&expected.app_id, 0.99, bundle, vec![]);
        result.name.clone_from(&expected.app_name);
        m.apply_scan_results(vec![result], cx);
        assert!(m.selected_ids.contains(&expected.app_id));
        let requests = build_import_requests(&m.matches, &m.selected_ids, &m.selected_source_by_id);
        assert_eq!(requests.len(), 1);
        assert_eq!(
            serde_json::to_value(&requests[0]).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
    });
}

#[gpui::test]
fn missing_links_have_a_separate_confirmation_without_any_import_candidates(
    cx: &mut TestAppContext,
) {
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        crate::modals::init_keybindings(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        AppStore::init(cx)
    });
    let modal = cx.update(|cx| {
        cx.new(|cx| {
            let mut m = AppImportModal::new(store, cx);
            m.unavailable.push(yezi_core::services::UnavailableLink {
                app_id: "acme/tool".into(),
                app_name: "Tool".into(),
                install_path: "Z:/fixture/bin/tool.exe".into(),
                installation_id: "instance-1".into(),
            });
            m
        })
    });
    let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        Root::new(modal.clone(), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let forget = vcx
        .debug_bounds("forget-unavailable-0")
        .expect("missing link must remain manageable");
    vcx.simulate_click(forget.center(), gpui::Modifiers::none());
    vcx.run_until_parked();
    modal.update(&mut vcx, |m, _| {
        assert_eq!(m.confirming_link.as_deref(), Some("instance-1"));
        assert!(m.selected_ids.is_empty() && !m.is_importing);
    });
}

#[gpui::test]
fn import_grows_with_its_matches_and_then_scrolls_the_list(cx: &mut TestAppContext) {
    let store = cx.update(|cx| {
        gpui_component::init(cx);
        crate::modals::init_keybindings(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        AppStore::init(cx)
    });
    let mut modal_entity = None;
    let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
        let m = cx.new(|cx| AppImportModal::new(store, cx));
        modal_entity = Some(m.clone());
        Root::new(m, window, cx)
    });
    let modal = modal_entity.unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(gpui::size(px(1280.), px(860.)));
    let heights = [1, 3, 40].map(|count| {
        let matches = (0..count)
            .map(|i| {
                let source = sample_candidate(SourceKind::Scoop, 0.9, None, None, Some("C:/tool"));
                sample_match(&format!("acme/tool-{i}"), 0.9, source, vec![])
            })
            .collect();
        modal.update(&mut vcx, |m, cx| m.apply_scan_results(matches, cx));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let shell = vcx.debug_bounds("modal-shell").unwrap();
        let first = vcx.debug_bounds("import-row-0").unwrap();
        let confirm = vcx.debug_bounds("import-confirm").unwrap();
        assert!(first.size.height > px(20.), "{count}: {first:?}");
        assert!(
            shell.contains(&first.center()),
            "{count}: {first:?} {shell:?}"
        );
        assert!(
            shell.contains(&confirm.center()),
            "{count}: {confirm:?} {shell:?}"
        );
        f32::from(shell.size.height)
    });
    let max = (860. - 40.) * 0.88;
    assert!(heights[0] < heights[1] && heights[1] < max, "{heights:?}");
    assert!((heights[2] - max).abs() <= 1., "{heights:?}");
}
