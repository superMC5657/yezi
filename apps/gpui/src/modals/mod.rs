//! YeZi 全局弹窗基础设施（`ModalHost` / `ModalShell`）与业务弹窗实现。

pub mod app_detail;
pub mod app_import;
pub mod collection_preview;
pub mod collection_share;
pub mod developer_profile;
pub mod install_confirm;
pub mod install_location;
pub mod launchpad_discussion;
pub mod launchpad_submit;
pub mod modal_host;
pub mod modal_shell;
pub mod plugins;
pub mod rules_manager;
pub mod share_badge;
pub mod tool_options;

pub use app_detail::AppDetailModal;
pub use app_import::AppImportModal;
pub use collection_preview::CollectionPreviewModal;
pub use collection_share::CollectionShareModal;
pub use developer_profile::DeveloperProfileModal;
pub use install_confirm::InstallConfirmDialog;
pub use launchpad_discussion::LaunchpadDiscussionModal;
pub use launchpad_submit::LaunchpadSubmitModal;
pub use modal_host::{
    init_keybindings, ModalEntry, ModalHost, ModalKind, ModalStack, ModalViewInstance,
};
pub use modal_shell::{modal_icon_button, ModalLayer, ModalShell, ModalSize};
pub use rules_manager::RulesManagerModal;
pub use share_badge::ShareBadgeModal;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::shell::MainShellView;
    use crate::stores::{AppStore, InstallConfirmKind, InstallConfirmRequest, OpenModal};
    use crate::theme;
    use gpui::{
        px, size, AppContext as _, Focusable as _, Keystroke, Modifiers, TestAppContext,
        VisualTestContext,
    };
    use gpui_component::Root;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    #[gpui::test]
    fn modal_stack_pushes_layers_and_distinguishes_blocking_gates(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let st = store.clone();
            let host = cx.new(|cx| ModalHost::new(st, window, cx));

            Root::new(host, window, cx)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let host = vcx.update(|window, cx| {
            let root = window.root::<Root>().unwrap().expect("Root view");
            let view = root.read(cx).view().clone();
            view.downcast::<ModalHost>().unwrap()
        });

        // Push base AppDetail, then Top RulesManager, then Confirm InstallConfirm
        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "acme/demo".to_string(),
                    force_refresh: false,
                },
                cx,
            );
            s.open_modal(OpenModal::RulesManager, cx);
        });
        vcx.update(|window, cx| {
            host.update(cx, |h, cx| h.sync_stack(window, cx));
        });

        host.read_with(&vcx, |h, _| {
            assert_eq!(h.stack().len(), 2);
            assert!(h.stack().can_close_top_on_escape());
            assert!(h.stack().can_close_top_on_backdrop());
            assert_eq!(h.stack().top().unwrap().kind, ModalKind::RulesManager);
            assert_eq!(h.stack().top().unwrap().layer, ModalLayer::Top);
        });

        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::InstallConfirm(InstallConfirmRequest {
                    app_id: "acme/demo".to_string(),
                    kind: InstallConfirmKind::DeepLink,
                }),
                cx,
            );
        });
        vcx.update(|window, cx| {
            host.update(cx, |h, cx| h.sync_stack(window, cx));
        });

        host.read_with(&vcx, |h, _| {
            assert_eq!(h.stack().len(), 3);
            let top = h.stack().top().unwrap();
            assert_eq!(top.kind, ModalKind::InstallConfirm);
            assert_eq!(top.layer, ModalLayer::Confirm);
            assert!(!top.is_blocking);
            assert!(h.stack().can_close_top_on_escape());
            assert!(h.stack().can_close_top_on_backdrop());
        });
    }

    #[gpui::test]
    fn modal_host_pops_layered_modals_on_escape_and_blocks_ctrl_k(cx: &mut TestAppContext) {
        let ((store, shell), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                crate::shell::init_keybindings(cx);
                init_keybindings(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);

                let st_win = store.clone();

                let s = cx.new(|cx| MainShellView::new(st_win, window, cx));

                ((store, s.clone()), Root::new(s, window, cx))
            });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1280.0), px(860.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // Open stacked modals: AppDetail (bottom) -> ShareBadge (top)
        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "acme/demo".to_string(),
                    force_refresh: false,
                },
                cx,
            );
            s.open_modal(
                OpenModal::ShareBadge {
                    app_id: "acme/demo".to_string(),
                },
                cx,
            );
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        cx.read(|cx| {
            assert_eq!(shell.read(cx).modal_stack(cx).len(), 2);
            assert!(shell.read(cx).has_open_modal(cx));
        });

        // Ctrl/Cmd+K must NOT focus TitleBar search box while modal is open
        let shortcut = if cfg!(target_os = "macos") {
            "cmd-k"
        } else {
            "ctrl-k"
        };
        vcx.simulate_keystrokes(shortcut);
        vcx.update(|window, cx| {
            let tb = shell.read(cx).titlebar();
            let search_focused = tb
                .read(cx)
                .search_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            assert!(
                !search_focused,
                "Ctrl/Cmd+K must be suppressed while a modal is open"
            );
        });

        // First Escape pops ShareBadge, keeping AppDetail open underneath
        vcx.update(|window, cx| {
            window.dispatch_keystroke(
                Keystroke {
                    key: "escape".to_string(),
                    key_char: None,
                    modifiers: Modifiers::none(),
                },
                cx,
            );
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            let stack = shell.read(cx).modal_stack(cx);
            assert_eq!(stack.len(), 1);
            assert!(matches!(stack[0], OpenModal::AppDetail { .. }));
        });

        // Second Escape pops AppDetail, leaving stack empty
        vcx.update(|window, cx| {
            window.dispatch_keystroke(
                Keystroke {
                    key: "escape".to_string(),
                    key_char: None,
                    modifiers: Modifiers::none(),
                },
                cx,
            );
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.read(|cx| {
            assert!(shell.read(cx).modal_stack(cx).is_empty());
            assert!(!shell.read(cx).has_open_modal(cx));
        });

        // Now Ctrl/Cmd+K works again after all modals close
        vcx.simulate_keystrokes(shortcut);
        vcx.update(|window, cx| {
            let tb = shell.read(cx).titlebar();
            let search_focused = tb
                .read(cx)
                .search_input()
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
            assert!(
                search_focused,
                "Ctrl/Cmd+K should focus TitleBar search once modals are closed"
            );
        });
    }

    #[gpui::test]
    fn install_confirm_dialog_handles_deeplink_and_unverified_gates_with_context(
        cx: &mut TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        // 1. DeepLink gate: Cancel & Confirm callbacks
        let confirmed_reqs: Rc<RefCell<Vec<InstallConfirmRequest>>> =
            Rc::new(RefCell::new(Vec::new()));
        let cancelled_reqs: Rc<RefCell<Vec<InstallConfirmRequest>>> =
            Rc::new(RefCell::new(Vec::new()));

        let dl_req = InstallConfirmRequest {
            app_id: "rustdesk/rustdesk".to_string(),
            kind: InstallConfirmKind::DeepLink,
        };
        let mut dialog_entity = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let req = dl_req.clone();
            let d = cx.new(|cx| InstallConfirmDialog::new(st, req, window, cx));
            dialog_entity = Some(d.clone());

            Root::new(d, window, cx)
        });
        let dialog = dialog_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        {
            let confirmed_c = Rc::clone(&confirmed_reqs);
            let cancelled_c = Rc::clone(&cancelled_reqs);
            dialog.update(&mut vcx, |d, _| {
                d.set_callbacks(
                    move |req, _, _| confirmed_c.borrow_mut().push(req.clone()),
                    move |req, _, _| cancelled_c.borrow_mut().push(req.clone()),
                );
            });
        }

        vcx.update(|window, cx| {
            dialog.update(cx, |d, cx| d.trigger_cancel(window, cx));
        });
        assert_eq!(
            cancelled_reqs.borrow().as_slice(),
            std::slice::from_ref(&dl_req)
        );
        assert!(confirmed_reqs.borrow().is_empty());

        vcx.update(|window, cx| {
            dialog.update(cx, |d, cx| d.trigger_confirm(window, cx));
        });
        assert_eq!(confirmed_reqs.borrow().as_slice(), &[dl_req]);

        // 2. UnverifiedAsset gate: preserves (app_id, asset_name, custom_install_dir, is_update)
        let unverified_req = InstallConfirmRequest {
            app_id: "acme/portable-tool".to_string(),
            kind: InstallConfirmKind::UnverifiedAsset {
                gate_id: 1,
                asset_name: Some("tool-win-x64.zip".to_string()),
                custom_install_dir: Some(PathBuf::from("D:/Portable/Tool")),
                is_update: true,
            },
        };
        let confirmed_unverified: Rc<RefCell<Vec<InstallConfirmRequest>>> =
            Rc::new(RefCell::new(Vec::new()));
        let cancelled_unverified: Rc<RefCell<Vec<InstallConfirmRequest>>> =
            Rc::new(RefCell::new(Vec::new()));

        let mut dialog2_entity = None;
        let st2 = store.clone();
        let handle2 = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let req = unverified_req.clone();
            let d = cx.new(|cx| InstallConfirmDialog::new(st2, req, window, cx));
            dialog2_entity = Some(d.clone());

            Root::new(d, window, cx)
        });
        let dialog2 = dialog2_entity.unwrap();
        let mut vcx2 = VisualTestContext::from_window(handle2.into(), cx);

        {
            let confirmed_c = Rc::clone(&confirmed_unverified);
            let cancelled_c = Rc::clone(&cancelled_unverified);
            dialog2.update(&mut vcx2, |d, _| {
                d.set_callbacks(
                    move |req, _, _| confirmed_c.borrow_mut().push(req.clone()),
                    move |req, _, _| cancelled_c.borrow_mut().push(req.clone()),
                );
            });
        }
        vcx2.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            dialog2.update(cx, |d, cx| d.trigger_confirm(window, cx));
        });
        assert_eq!(confirmed_unverified.borrow().as_slice(), &[unverified_req]);
        assert!(cancelled_unverified.borrow().is_empty());
    }

    #[gpui::test]
    fn app_detail_modal_loads_switches_drops_stale_responses_and_tracks_downloads(
        cx: &mut TestAppContext,
    ) {
        use yezi_core::models::{AppCore, AppDetail, DownloadProgressPayload, ReleaseAsset};

        let store = cx.update(|cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let m = cx.new(|cx| AppDetailModal::new(st, "acme/alpha".to_string(), false, cx));
            modal_entity = Some(m.clone());

            Root::new(m, window, cx)
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let initial_seq = modal.read_with(&vcx, |m, _| m.req_seq());

        let detail_alpha = AppDetail {
            release_target: None,
            release: None,
            core: AppCore {
                id: "acme/alpha".to_string(),
                name: "Alpha Tool".to_string(),
                description_en: Some("Fast alpha utility".to_string()),
                owner: "acme".to_string(),
                repo: "alpha".to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "Alpha".to_string(),
                stars: 1200,
                forks: 50,
                license: "MIT".to_string(),
                latest_version: "v1.2.0".to_string(),
                category: "dev".to_string(),
                category_name: "Development".to_string(),
                is_verified: true,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: Some("https://alpha.example.dev".to_string()),
                platforms: vec!["windows".to_string(), "linux".to_string()],
                is_cataloged: Some(true),
                source: Some("remote".to_string()),
                status: None,
                added_at: None,
                released_at: None,
                alternatives: vec!["ClosedTool".to_string()],
            },
            changelog: String::new(),
            readme_markdown: "# Alpha\n\n> [!NOTE]\n> Works offline.\n".to_string(),
            readme_variants: None,
            releases: vec![
                ReleaseAsset {
                    upstream_id: None,
                    name: "alpha-win-x64.msi".to_string(),
                    download_url: "https://example.com/alpha.msi".to_string(),
                    size_bytes: 10_000_000,
                    sha256: Some("aa".repeat(32)),
                    os: "windows".to_string(),
                    arch: "x86_64".to_string(),
                    kind: "msi".to_string(),
                    recommended: true,
                    actions: None,
                },
                ReleaseAsset {
                    upstream_id: None,
                    name: "alpha-linux-x64.AppImage".to_string(),
                    download_url: "https://example.com/alpha.AppImage".to_string(),
                    size_bytes: 12_000_000,
                    sha256: None,
                    os: "linux".to_string(),
                    arch: "x86_64".to_string(),
                    kind: "appimage".to_string(),
                    recommended: false,
                    actions: None,
                },
            ],
            cached_at: Some(1_700_000_000),
            is_stale: None,
            is_private: false,
        };

        let applied = modal.update(&mut vcx, |m, cx| {
            m.apply_loaded_detail(initial_seq, detail_alpha.clone(), cx)
        });
        assert!(applied);

        // Simulate active download progress in DownloadStore and render
        store.update(&mut vcx, |s, cx| {
            let meta = crate::stores::DownloadTaskMeta {
                app_name: "Alpha Tool".to_string(),
                icon: None,
                icon_bg: None,
            };
            s.downloads.apply_progress(
                &DownloadProgressPayload {
                    attempt_id: None,
                    task_id: "acme/alpha".to_string(),
                    downloaded_bytes: 500,
                    total_bytes: 1000,
                    speed_bytes_per_sec: 128,
                    state: yezi_core::models::DownloadState::Downloading,
                    message: None,
                    file_name: Some("alpha-win-x64.msi".to_string()),
                },
                meta,
            );
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // The existing primary action stays in the narrow, enlarged detail
        // even when an installer supplies a long path and dependency list.
        let diagnostic = format!(
            "Missing dependencies: {}\n/opt/{}/tool",
            ["lib-one", "lib-two", "lib-three"].repeat(8).join(", "),
            "w".repeat(280)
        );
        store.update(&mut vcx, |s, cx| {
            s.downloads.mark_error("acme/alpha", &diagnostic);
            cx.notify();
        });
        vcx.simulate_resize(size(px(360.), px(640.)));
        vcx.update(|window, cx| {
            crate::theme::set_font_scale(crate::theme::FontScale::Large, Some(window), cx);
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let primary = vcx
            .debug_bounds("detail-primary-action-btn")
            .expect("existing detail primary action");
        assert!(
            primary.size.width > px(0.) && primary.left() >= px(0.) && primary.right() <= px(360.),
            "{primary:?}"
        );
        let label = vcx
            .debug_bounds("installer-focused-diagnostic")
            .expect("visible diagnostic");
        assert!(
            label.left() >= px(0.) && label.right() <= px(360.),
            "{label:?}"
        );
        vcx.simulate_click(
            gpui::point(label.center().x, label.top() + px(2.)),
            gpui::Modifiers::none(),
        );
        let key = vcx.update(|_, cx| {
            if cx.platform_info().is_mac() {
                "cmd-c"
            } else {
                "ctrl-c"
            }
        });
        crate::components::app_card::press_card_key(&mut vcx, key);
        assert_eq!(
            vcx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
                .as_deref(),
            Some(diagnostic.as_str())
        );

        // Toggle assets and select second asset
        modal.update(&mut vcx, |m, cx| {
            m.toggle_show_all_assets(cx);
            m.select_asset("alpha-linux-x64.AppImage".to_string(), cx);
        });
        modal.read_with(&vcx, |m, _| {
            assert!(m.show_all_assets());
            assert_eq!(m.selected_asset_name(), Some("alpha-linux-x64.AppImage"));
        });

        // A completed receipt is available in the task list regardless. A detail
        // must not attach it to another release just because its filename matches.
        for signed in [true, false] {
            let mut original = detail_alpha.clone();
            let file = &mut original.releases[1];
            file.upstream_id = Some("9007199254740997".to_string());
            file.sha256 = signed.then(|| "ad".repeat(32));
            let token =
                yezi_core::installer::download::source_token(&original.core.latest_version, file);
            let filename = file.name.clone();
            store.update(&mut vcx, |s, cx| {
                s.downloads.begin_task(
                    "acme/alpha",
                    crate::stores::DownloadTaskMode::DownloadOnly,
                    Some(&filename),
                    None,
                    Default::default(),
                );
                s.downloads.mark_completed(
                    "acme/alpha",
                    &yezi_core::installer::DownloadAssetResult {
                        file_path: std::path::PathBuf::from("/fixture/released"),
                        file_name: filename.clone(),
                        dir: std::path::PathBuf::from("/fixture"),
                        sha256: "ad".repeat(32),
                        verified: signed,
                        source_token: token.clone(),
                    },
                );
                cx.notify();
            });
            for (step, expected) in [
                (0, true),
                (1, signed),
                (2, false),
                (3, true),
                (4, signed),
                (5, true),
            ] {
                let mut projected = original.clone();
                match step {
                    1 => projected.releases[1].download_url.push_str("?other"),
                    2 if signed => projected.releases[1].sha256 = Some("bc".repeat(32)),
                    2 => projected.releases[1].upstream_id = Some("9007199254740998".into()),
                    3 => projected.cached_at = Some(1_700_000_001),
                    4 => projected.releases[1].size_bytes += 1,
                    _ => {}
                }
                modal.update(&mut vcx, |m, cx| {
                    assert!(m.apply_loaded_detail(m.req_seq(), projected, cx));
                });
                vcx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
                vcx.run_until_parked();
                assert_eq!(
                    vcx.debug_bounds("detail-reveal-download").is_some(),
                    expected
                );
                store.read_with(&vcx, |s, _| {
                    assert!(s.downloads.get("acme/alpha").unwrap().file_path.is_some())
                });
            }
        }

        // A synthetic frame with no Core transfer must not hang in “cancelling”.
        store.update(&mut vcx, |s, cx| {
            s.cancel_download("acme/alpha", cx);
        });
        store.read_with(&vcx, |s, _| {
            assert!(!s.downloads.get("acme/alpha").unwrap().is_cancelling);
        });

        // Switch app in-place (like clicking a Similar App card) -> stale response for initial_seq is dropped
        vcx.update(|window, cx| {
            modal.update(cx, |m, cx| {
                m.switch_app("acme/beta".to_string(), false, window, cx);
            });
        });
        let dropped = modal.update(&mut vcx, |m, cx| {
            m.apply_loaded_detail(initial_seq, detail_alpha, cx)
        });
        assert!(
            !dropped,
            "stale response from previous app_id seq must be discarded"
        );
        modal.read_with(&vcx, |m, _| {
            assert_eq!(m.current_app_id(), "acme/beta");
            assert!(m.detail().is_none());
        });
    }
}
