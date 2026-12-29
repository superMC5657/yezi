use super::*;
use crate::modals::{ModalHost, ModalViewInstance};
use gpui::{px, size, TestAppContext, VisualTestContext};
use gpui_component::Root;
use serde_json::json;
use std::sync::Arc;
use yezi_core::services::plugins::RuntimeInfo;

fn example() -> Installed {
    serde_json::from_value(json!({
        "package": {"source":"local","digest":"abc","manifest":{
            "id":"sample.one","name":"Sample","version":"1.0.0","api":1,"entry":"index.js",
            "permissions":{"content":["readme"],"network":[]},
            "commands":[{"id":"echo","title":"Echo","location":"app.readme.actions"}],
            "settings":[{"id":"route","kind":"dynamic","title":"Model"}]
        }},
        "enabled":true,"generation":"first","settings":{"route":"default"}
    }))
    .unwrap()
}

fn snapshot() -> Arc<Snapshot> {
    Arc::new(Snapshot {
        storage_error: false,
        revision: 1,
        development: true,
        bundled: vec![],
        plugins: [("sample.one".into(), example())].into(),
        runtime: RuntimeInfo {
            state: RuntimeState::Missing,
            ..Default::default()
        },
        diagnostics: vec![],
    })
}

fn draw(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

#[gpui::test]
fn plugin_dialog_checks_location_consent_and_discards_late_results(cx: &mut TestAppContext) {
    let ((store, host), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                s.plugins = Some(snapshot());
                cx.notify();
            });
            let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
            ((store, host.clone()), Root::new(host, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(900.), px(800.)));
    vcx.update(|_, cx| {
        assert!(has_commands(Kind::Readme, cx));
        assert!(!has_commands(Kind::Changelog, cx));
    });
    let reference = Reference {
        app_id: "org/repo".into(),
        language: "".into(),
        digest: "abc".into(),
        kind: Kind::Readme,
        release_id: None,
        tag: None,
    };
    store.update(&mut vcx, |s, cx| {
        s.open_modal(OpenModal::Plugins(Some(reference)), cx)
    });
    draw(&mut vcx);
    let dialog = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
        ModalViewInstance::Plugins(dialog) => dialog.clone(),
        _ => panic!("plugin dialog missing"),
    });
    dialog.update(&mut vcx, |d, cx| {
        assert!(!d.verified);
        assert_eq!(d.access, Access::Once);
        d.verified = true;
        d.receive(
            Ok(Reply::Prompt(Box::new(Prompt {
                permit: "test".into(),
                granted: false,
                repo: "org/repo".into(),
                account: "demo".into(),
                plugin: example(),
                command: "echo".into(),
            }))),
            None,
        );
        cx.notify();
    });
    draw(&mut vcx);
    for access in [Access::Once, Access::Session, Access::Always] {
        dialog.update(&mut vcx, |d, cx| {
            d.access = access;
            d.busy = true;
            assert!(!d.can_cancel());
            d.request = Some(request_id());
            assert!(d.can_cancel());
            let ticket = d.epoch;
            assert!(d.accepts(ticket, cx));
            d.reset(cx);
            d.busy = true;
            assert!(!d.accepts(ticket, cx));
            assert_eq!(d.access, Access::Once);
            d.busy = false;
        });
    }
    dialog.update(&mut vcx,|d,cx|{
        d.receive(Err(Error::Download),None);
        assert_eq!(d.error,Some(Error::Download));
        d.reset(cx);
        d.generation=Some(("sample.one".into(),"first".into()));
        d.receive(Ok(Reply::Output(json!({"type":"markdown","content":"<script>not active</script> ![image](https://invalid.example/)"}))),None);
        assert!(matches!(d.page,Page::Output(_)));
        cx.notify();
    });
    draw(&mut vcx);
    store.update(&mut vcx, |s, cx| {
        let p = Arc::make_mut(s.plugins.as_mut().unwrap())
            .plugins
            .get_mut("sample.one")
            .unwrap();
        p.enabled = false;
        p.generation = "revoked".into();
        cx.notify();
    });
    draw(&mut vcx);
    dialog.read_with(&vcx, |d, cx| {
        assert!(matches!(d.page, Page::List));
        assert!(!has_commands(Kind::Readme, cx));
    });
    dialog.update(&mut vcx, |d, cx| {
        d.source = None;
        d.generation = Some(("sample.one".into(), "revoked".into()));
        d.page = Page::Editor(Editor {
            id: "sample.one".into(),
            settings: example().settings,
            fields: Default::default(),
            options: Default::default(),
        });
        d.busy = true;
        d.request = Some(request_id());
        cx.notify();
    });
    store.update(&mut vcx, |s, cx| {
        Arc::make_mut(s.plugins.as_mut().unwrap())
            .plugins
            .get_mut("sample.one")
            .unwrap()
            .generation = "restored".into();
        cx.notify();
    });
    draw(&mut vcx);
    dialog.read_with(&vcx, |d, _| {
        assert!(matches!(d.page, Page::List));
        assert!(!d.busy && d.request.is_none());
        assert!(!example().can_read_options(RuntimeState::Unsupported));
        assert!(example().can_read_options(RuntimeState::Ready));
    });
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(host.read_with(&vcx, |h, _| h.stack().is_empty()));
}

#[gpui::test]
fn plugin_options_keep_previous_settings_on_failure(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        let store = AppStore::init(cx);
        let dialog = cx.new(|cx| PluginDialog::new(store, None, cx));
        dialog.update(cx, |d, _| {
            d.page = Page::Editor(Editor {
                id: "sample.one".into(),
                settings: example().settings,
                fields: Default::default(),
                options: Default::default(),
            });
            d.receive(Err(Error::Execution), Some("route".into()));
            assert_eq!(d.error, Some(Error::Execution));
            let Page::Editor(editor) = &d.page else {
                panic!("lost editor")
            };
            assert_eq!(editor.settings["route"], "default");
            d.receive(
                Ok(Reply::Output(json!(["first", "second"]))),
                Some("route".into()),
            );
            let Page::Editor(editor) = &d.page else {
                panic!("lost editor")
            };
            assert_eq!(editor.options["route"], ["first", "second"]);
        });
    });
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[gpui::test]
#[ignore = "Requires isolated packages and a pinned Bun executable"]
fn fixed_plugin_packages(cx: &mut TestAppContext) {
    use crate::test_support::wait_until;
    use yezi_core::{
        config::ReleaseChannel,
        runtime::{BootstrapOptions, CoreRuntime},
    };
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let runtime = crate::app_runtime::build_tokio_runtime().unwrap();
    let mut opts =
        BootstrapOptions::new(runtime.handle().clone()).with_channel(ReleaseChannel::Preview);
    opts.data_dir = Some(dir.path().to_owned());
    opts.background_tasks = false;
    opts.register_protocol = false;
    opts.init_logger = false;
    let core = CoreRuntime::bootstrap(opts).unwrap();
    let packages = std::path::PathBuf::from(std::env::var_os("YEZI_TEST_PACKAGES").unwrap());
    let build = core.plugins.snapshot().runtime;
    let dest = dir
        .path()
        .join("plugins")
        .join(core.channel.as_str())
        .join("runtime")
        .join(build.version);
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::copy(
        std::env::var_os("YEZI_TEST_BUN_EXE").unwrap(),
        dest.join("bun.exe"),
    )
    .unwrap();
    let pin = yezi_core::config::ProjectConfig::default().plugins;
    assert_eq!(
        yezi_core::sha256_digest_hex(&std::fs::read(dest.join("bun.exe")).unwrap()),
        pin["windows-x86_64"]["binary"].as_str().unwrap()
    );

    let dialog = cx.update(|cx| {
        crate::window::init_components(cx);
        Locale::init(cx, Locale::EnUs);
        YeziGlobal::init(cx, core.clone(), runtime.clone());
        crate::theme::init(cx);
        let store = cx.new(|cx| AppStore::new(cx));
        store.update(cx, |s, cx| s.open_modal(OpenModal::Plugins(None), cx));
        cx.new(|cx| PluginDialog::new(store, None, cx))
    });
    let submit = |cx: &mut TestAppContext, action| {
        cx.update(|cx| dialog.update(cx, |d, cx| d.submit(action, cx)));
        wait_until(cx, |cx| !dialog.read(cx).busy);
        cx.read(|cx| assert_eq!(dialog.read(cx).error, None));
    };
    let mut entries = vec![];
    for name in ["a.zip", "b.zip"] {
        submit(
            cx,
            Action::Preview {
                path: packages.join(name),
            },
        );
        let (id, key, token) = cx.read(|cx| {
            let Page::Preview(p) = &dialog.read(cx).page else {
                panic!("expected preview")
            };
            let key = p
                .package
                .manifest
                .settings
                .iter()
                .find(|s| s.kind == SettingKind::Dynamic)
                .unwrap()
                .id
                .clone();
            (p.id.clone(), key, p.token.clone())
        });
        submit(
            cx,
            Action::Install {
                token,
                enable: true,
            },
        );
        entries.push((id, key));
    }
    assert!(core.plugins.snapshot().runtime.pid.is_none());
    let mut pid = None;
    for (id, key) in &entries {
        cx.update(|cx| {
            dialog.update(cx, |d, _| {
                d.page = Page::Editor(Editor {
                    id: id.clone(),
                    settings: Default::default(),
                    fields: Default::default(),
                    options: Default::default(),
                });
            })
        });
        submit(
            cx,
            Action::Options {
                id: id.clone(),
                key: key.clone(),
                request: request_id(),
                locale: "en-US".into(),
            },
        );
        cx.read(|cx| {
            let Page::Editor(e) = &dialog.read(cx).page else {
                panic!("expected editor")
            };
            assert!(!e.options[key].is_empty());
        });
        let next = core.plugins.snapshot().runtime.pid.unwrap();
        assert_eq!(*pid.get_or_insert(next), next);
        println!("GPUI {id} · PID {next}");
    }
    for (id, _) in entries {
        submit(cx, Action::Remove { id, purge: true });
    }
    assert!(core.plugins.snapshot().plugins.is_empty());
    assert!(runtime.block_on(core.shutdown()));
    assert!(core.plugins.snapshot().runtime.pid.is_none());
}
