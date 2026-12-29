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
        bundle_error: false,
        discovery: vec![],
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
fn plugin_manager_places_actions_and_runtime_in_separate_regions(cx: &mut TestAppContext) {
    use crate::components::app_card::press_card_key;
    let ((store, host), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            let mut snap = snapshot();
            let data = Arc::make_mut(&mut snap);
            data.plugins.clear();
            data.runtime.state = RuntimeState::Ready;
            data.runtime.disk = 162563160;
            data.runtime.version = "1.5.0".into();
            data.runtime.target = "windows-x86_64".into();
            store.update(cx, |s, cx| {
                s.plugins = Some(snap);
                cx.notify();
            });
            let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
            ((store, host.clone()), Root::new(host, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(900.), px(800.)));
    store.update(&mut vcx, |s, cx| s.open_modal(OpenModal::Plugins(None), cx));
    draw(&mut vcx);
    let dialog = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
        ModalViewInstance::Plugins(dialog) => dialog.clone(),
        _ => panic!("plugin dialog missing"),
    });
    let shell = vcx.debug_bounds("modal-shell").unwrap();
    let choose = vcx.debug_bounds("choose").unwrap();
    let footer = vcx.debug_bounds("plugin-runtime-toggle").unwrap();
    assert!(
        choose.center().y > shell.center().y && choose.center().y < footer.origin.y,
        "{shell:?} {choose:?} {footer:?}"
    );
    assert!((choose.center().x - shell.center().x).abs() < px(3.));
    assert!(vcx.debug_bounds("plugin-runtime-details").is_none());
    assert!(vcx.debug_bounds("development").is_none());
    let click = |vcx: &mut VisualTestContext, selector: &'static str| {
        let point = vcx.debug_bounds(selector).unwrap().center();
        vcx.simulate_click(point, gpui::Modifiers::none());
        draw(vcx);
    };
    let runtime = |vcx: &mut VisualTestContext, state| {
        store.update(vcx, |s, cx| {
            let data = Arc::make_mut(s.plugins.as_mut().unwrap());
            data.revision += 1;
            data.runtime.state = state;
            data.runtime.bytes = 81_664_439;
            data.runtime.downloaded = 40_000_000;
            data.runtime.error = (state == RuntimeState::Failed).then_some(Error::Io);
            cx.notify();
        });
        draw(vcx);
    };
    runtime(&mut vcx, RuntimeState::Preparing);
    assert!(vcx.debug_bounds("plugin-runtime-progress").is_some());
    assert!(vcx.debug_bounds("plugin-runtime-details").is_none());
    click(&mut vcx, "plugin-runtime-toggle");
    assert!(vcx.debug_bounds("repair").is_none());
    runtime(&mut vcx, RuntimeState::Ready);
    assert!(vcx.debug_bounds("plugin-runtime-progress").is_none());
    assert!(vcx.debug_bounds("repair").is_some());
    click(&mut vcx, "clean");
    assert!(vcx.debug_bounds("clean-now").is_some());
    press_card_key(&mut vcx, "enter");
    assert!(
        vcx.debug_bounds("clean-now").is_none(),
        "Cancel keeps keyboard focus"
    );
    press_card_key(&mut vcx, "enter");
    assert!(
        vcx.debug_bounds("clean-now").is_some(),
        "focus returns to Clean"
    );
    press_card_key(&mut vcx, "enter");
    click(&mut vcx, "repair");
    assert!(vcx.debug_bounds("plugin-maintenance-note").is_some());
    assert!(vcx.debug_bounds("repair-now").is_some());
    assert!(!dialog.read_with(&vcx, |d, _| d.busy));
    press_card_key(&mut vcx, "enter");
    assert!(vcx.debug_bounds("repair-now").is_none());
    runtime(&mut vcx, RuntimeState::Failed);
    dialog.update(&mut vcx, |d, cx| {
        d.finish_maintenance(Err(Error::Io));
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("plugin-runtime-error").is_some());
    assert!(vcx.debug_bounds("plugin-operation-error").is_none());
    dialog.update(&mut vcx, |d, cx| d.reset(cx));
    draw(&mut vcx);
    assert!(vcx.debug_bounds("plugin-runtime-error").is_some());
    runtime(&mut vcx, RuntimeState::Ready);
    click(&mut vcx, "clean");
    click(&mut vcx, "plugin-tools");
    assert!(vcx.debug_bounds("development").is_some());
    assert!(vcx.debug_bounds("plugin-runtime-toggle").is_none());
    click(&mut vcx, "back");
    assert!(vcx.debug_bounds("clean-now").is_none());
    store.update(&mut vcx, |s, cx| {
        let mut snap = snapshot();
        let data = Arc::make_mut(&mut snap);
        data.development = false;
        data.diagnostics
            .push(yezi_core::services::plugins::Diagnostic {
                id: "sample.one".into(),
                version: "1.0.0".into(),
                phase: "load".into(),
                elapsed_ms: 12,
                at: 0,
                error: None,
            });
        s.plugins = Some(snap);
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("plugin-tools").is_none());
    click(&mut vcx, "diagnostics");
    assert!(vcx.debug_bounds("development").is_none());
    click(&mut vcx, "back");
    assert!(vcx.debug_bounds("plugin-switch").is_some());
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        data.diagnostics.clear();
        data.runtime.disk = 162_563_160;
        data.runtime.state = RuntimeState::Ready;
        cx.notify();
    });
    draw(&mut vcx);
    click(&mut vcx, "clean");
    click(&mut vcx, "plugin-switch");
    assert!(vcx.debug_bounds("clean-now").is_none());
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        data.plugins.get_mut("sample.one").unwrap().paused = Some("Timeout".into());
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("plugin-paused").is_some());
    assert!(vcx.debug_bounds("plugin-switch").is_none());
    assert!(vcx.debug_bounds("resume").is_some());
    click(&mut vcx, "plugin-settings");
    let load = vcx.debug_bounds("load-route").unwrap();
    let save = vcx.debug_bounds("save").unwrap();
    let remove = vcx.debug_bounds("remove").unwrap();
    assert!(load.bottom() < save.top() && remove.center().x < save.center().x);
    assert!(vcx.debug_bounds("modal-shell").unwrap().size.height < shell.size.height);
    assert!(vcx.debug_bounds("plugin-technical").is_none());
    assert!(vcx.debug_bounds("revoke").is_none());
    click(&mut vcx, "plugin-details");
    assert!(vcx.debug_bounds("plugin-technical").is_some());
    let access = vcx.debug_bounds("plugin-access-facts").unwrap();
    let metadata = vcx.debug_bounds("plugin-metadata").unwrap();
    assert!(access.bottom() <= metadata.top());
    click(&mut vcx, "plugin-details");
    assert!(vcx.debug_bounds("plugin-technical").is_none());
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
                selection: vec![],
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
    let back = vcx.debug_bounds("back").unwrap();
    let run = vcx.debug_bounds("run").unwrap();
    assert_eq!(back.center().y, run.center().y);
    assert!(
        back.center().x < run.center().x
            && run.bottom() < vcx.debug_bounds("modal-shell").unwrap().bottom()
    );
    assert!(vcx.debug_bounds("access-duration").is_some());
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
            assert_eq!(
                editor.options["route"]
                    .iter()
                    .map(Choice::display)
                    .collect::<Vec<_>>(),
                ["first", "second"]
            );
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
    opts.plugin_resources = std::env::var_os("YEZI_TEST_OFFICIAL").map(Into::into);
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
    if let Some(v2) = std::env::var_os("YEZI_TEST_V2") {
        let references = yezi_core::services::plugins::fixtures::seed(&core);
        submit(
            cx,
            Action::Preview {
                path: std::path::PathBuf::from(v2).join("content.zip"),
            },
        );
        let (id, token) = cx.read(|cx| {
            let Page::Preview(p) = &dialog.read(cx).page else {
                panic!()
            };
            (p.id.clone(), p.token.clone())
        });
        submit(
            cx,
            Action::Install {
                token,
                enable: true,
            },
        );
        cx.update(|cx| {
            dialog.update(cx, |d, _| {
                d.page = Page::Editor(Editor {
                    id: id.clone(),
                    settings: Default::default(),
                    fields: Default::default(),
                    options: Default::default(),
                })
            })
        });
        submit(
            cx,
            Action::Options {
                id: id.clone(),
                key: "route".into(),
                request: request_id(),
                locale: "en-US".into(),
            },
        );
        cx.read(|cx| {
            let Page::Editor(e) = &dialog.read(cx).page else {
                panic!()
            };
            assert_eq!(e.options["route"][0].value, "team/A");
        });
        submit(
            cx,
            Action::Configure {
                id: id.clone(),
                settings: [
                    ("compact".into(), "true".into()),
                    ("route".into(), "team/A".into()),
                ]
                .into(),
            },
        );
        for (command, reference) in ["echo", "changes"].into_iter().zip(references) {
            submit(
                cx,
                Action::Authorize {
                    id: id.clone(),
                    command: command.into(),
                    reference,
                    request: request_id(),
                    locale: "en-US".into(),
                },
            );
            let permit = cx.read(|cx| {
                let Page::Permission(p) = &dialog.read(cx).page else {
                    panic!()
                };
                assert!(!p.granted);
                p.permit.clone()
            });
            submit(
                cx,
                Action::Run {
                    permit,
                    access: Access::Session,
                },
            );
            cx.read(|cx| {
                let Page::Output(result) = &dialog.read(cx).page else {
                    panic!()
                };
                assert_eq!(
                    result.copy_text(Locale::EnUs),
                    format!("verified {command}")
                );
            });
        }
        assert_eq!(core.plugins.snapshot().runtime.pid, pid);
        println!("GPUI v2 {id} · 2 commands, shared pid={pid:?}");
        submit(cx, Action::Remove { id, purge: true });
    }
    if std::env::var_os("YEZI_TEST_OFFICIAL").is_some() {
        exercise_distribution(cx, &core, &dialog, submit, pid.unwrap(), &entries);
    }
    for (id, _) in entries {
        submit(cx, Action::Remove { id, purge: true });
    }
    assert!(core.plugins.snapshot().plugins.is_empty());
    assert!(runtime.block_on(core.shutdown()));
    assert!(core.plugins.snapshot().runtime.pid.is_none());
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn exercise_distribution(
    cx: &mut TestAppContext,
    core: &yezi_core::runtime::CoreRuntime,
    dialog: &gpui::Entity<PluginDialog>,
    submit: impl Fn(&mut TestAppContext, Action),
    pid: u32,
    legacy: &[(String, String)],
) {
    let references = yezi_core::services::plugins::fixtures::seed(core);
    let before = core.plugins.snapshot();
    let legacy_echo = |cx: &mut TestAppContext, pos: usize, granted: bool| {
        submit(
            cx,
            Action::Authorize {
                id: legacy[pos].0.clone(),
                command: "echo".into(),
                reference: references[0].clone(),
                request: request_id(),
                locale: "en-US".into(),
            },
        );
        let permit = cx.read(|cx| {
            let Page::Permission(p) = &dialog.read(cx).page else {
                panic!("no legacy prompt")
            };
            assert_eq!(p.granted, granted);
            p.permit.clone()
        });
        let action = Action::Run {
            permit,
            access: Access::Session,
        };
        if pos == 1 {
            cx.update(|cx| dialog.update(cx, |d, cx| d.submit(action, cx)));
            crate::test_support::wait_until(cx, |cx| !dialog.read(cx).busy);
            cx.read(|cx| assert_eq!(dialog.read(cx).error, Some(Error::Execution)));
        } else {
            submit(cx, action);
            cx.read(|cx| {
                let Page::Output(out) = &dialog.read(cx).page else {
                    panic!("no v1 output")
                };
                assert!(out.copy_text(Locale::EnUs).contains("Sample README"));
            });
        }
    };
    assert_eq!(before.discovery.len(), 2);
    for (index, offer) in before.discovery.iter().enumerate() {
        let id = offer.package.manifest.id.clone();
        submit(cx, Action::Bundled { name: id.clone() });
        let token = cx.read(|cx| {
            let Page::Preview(p) = &dialog.read(cx).page else {
                panic!("expected preview")
            };
            assert_eq!(p.package.digest, offer.package.digest);
            p.token.clone()
        });
        submit(
            cx,
            Action::Install {
                token,
                enable: true,
            },
        );
        cx.update(|cx| {
            dialog.update(cx, |d, _| {
                d.page = Page::Editor(Editor {
                    id: id.clone(),
                    settings: core.plugins.snapshot().plugins[&id].settings.clone(),
                    fields: Default::default(),
                    options: Default::default(),
                });
            })
        });
        submit(
            cx,
            Action::Options {
                id: id.clone(),
                key: "model".into(),
                locale: "zh-CN".into(),
                request: request_id(),
            },
        );
        let route = cx.read(|cx| {
            let Page::Editor(e) = &dialog.read(cx).page else {
                panic!("missing editor")
            };
            assert!(!e.settings.contains_key("model"));
            e.options["model"][index].value.clone()
        });
        assert_eq!(route, ["org/one/A", "team.group"][index]);
        submit(
            cx,
            Action::Configure {
                id,
                settings: [("model".into(), route)].into(),
            },
        );
    }
    legacy_echo(cx, 0, false);
    submit(
        cx,
        Action::Configure {
            id: legacy[1].0.clone(),
            settings: [("mode".into(), "fail".into())].into(),
        },
    );
    legacy_echo(cx, 1, false);
    let configured = core.plugins.snapshot();
    assert_eq!(
        configured.plugins[&legacy[1].0].paused.as_deref(),
        Some("Execution")
    );
    assert_eq!(configured.plugins.len(), 4);
    let mut commands = 0;
    for (index, offer) in before.discovery.iter().enumerate() {
        let id = offer.package.manifest.id.clone();
        for (pos, reference) in references.iter().enumerate() {
            let command = offer
                .package
                .manifest
                .commands
                .iter()
                .find(|c| c.location == reference.kind.location())
                .unwrap()
                .id
                .clone();
            let authorize = |request: String| Action::Authorize {
                id: id.clone(),
                command: command.clone(),
                reference: reference.clone(),
                request,
                locale: ["en-US", "zh-CN"][pos].into(),
            };
            submit(cx, authorize(request_id()));
            let permit = cx.read(|cx| {
                let Page::Permission(p) = &dialog.read(cx).page else {
                    panic!("missing prompt")
                };
                assert!(!p.granted);
                assert_eq!(
                    p.plugin.settings["model"],
                    ["org/one/A", "team.group"][index]
                );
                p.permit.clone()
            });
            submit(
                cx,
                Action::Run {
                    permit,
                    access: [Access::Session, Access::Always][pos],
                },
            );
            cx.read(|cx| {
                let Page::Output(o) = &dialog.read(cx).page else {
                    panic!("missing result")
                };
                assert!(o
                    .copy_text(Locale::EnUs)
                    .contains(["Sample", "Windows 7"][pos]));
            });
            let request = request_id();
            submit(cx, authorize(request.clone()));
            cx.read(|cx| assert!(matches!(&dialog.read(cx).page,Page::Permission(p) if p.granted)));
            submit(cx, Action::Cancel { request });
            commands += 1;
        }
        submit(cx, Action::Revoke { id: id.clone() });
        let s = core.plugins.snapshot();
        assert!(s.plugins[&id].grants.is_empty());
        assert_eq!(s.runtime.pid, Some(pid));
        submit(cx, Action::Remove { id, purge: true });
    }
    assert_eq!(commands, 4);
    let snapshot = core.plugins.snapshot();
    for (id, _) in legacy {
        assert_eq!(
            serde_json::to_value(&snapshot.plugins[id]).unwrap(),
            serde_json::to_value(&configured.plugins[id]).unwrap()
        );
    }
    legacy_echo(cx, 0, true);
    assert_eq!(snapshot.discovery.len(), 2);
    println!("GPUI distribution: {commands} commands, PID {pid}");
}

#[gpui::test]
fn plugin_v2_options_keep_ids_independent_from_labels(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::ZhCn);
        crate::theme::init(cx);
        let store = AppStore::init(cx);
        let dialog = cx.new(|cx| PluginDialog::new(store, None, cx));
        dialog.update(cx, |d, cx| {
            d.page = Page::Editor(Editor {
                id: "sample.one".into(),
                settings: Settings::new(),
                fields: Default::default(),
                options: Default::default(),
            });
            d.receive(
                Ok(Reply::Output(
                    json!([{"label":"Same","value":"group/A"},{"label":"Same","value":"group/B"}]),
                )),
                Some("route".into()),
            );
            assert_eq!(d.error, None);
            let Page::Editor(editor) = &d.page else {
                panic!()
            };
            assert!(!editor.settings.contains_key("route"));
            assert_eq!(editor.options["route"][1].value, "group/B");
            assert_eq!(editor.options["route"][1].display(), "Same · group/B");
            d.generation = Some(("sample.one".into(), "first".into()));
            d.request = Some("options".into());
            d.busy = true;
            let old = d.epoch;
            d.cancel_operation(cx);
            assert!(!d.busy && d.generation.is_some() && d.epoch > old);
            assert!(matches!(&d.page, Page::Editor(editor) if editor.options["route"].len()==2));
        });
    });
}

#[gpui::test]
fn plugin_table_keeps_trusted_names_and_localizes_missing_cells(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        Locale::init(cx, Locale::EnUs);
        crate::theme::init(cx);
        let store = AppStore::init(cx);
        let dialog = cx.new(|cx| PluginDialog::new(store, None, cx));
        dialog.update(cx, |d, _| {
            d.receive(
                Ok(Reply::Output(
                    json!({"type":"table","columns":[{"key":"v","title":"Version"}],
                "rows":[{"name":"Example","ref":"short","cells":{"v":null}}]}),
                )),
                None,
            );
            let Page::Output(output) = &d.page else {
                panic!("table unavailable")
            };
            assert_eq!(
                output.copy_text(Locale::EnUs),
                "Application\tVersion\nExample\tNo data"
            );
            assert_eq!(
                output.copy_text(Locale::ZhCn),
                "应用\tVersion\nExample\t暂无数据"
            );
            let multi: Output = serde_json::from_value(
                json!({"type":"table","columns":[{"key":"v","title":"A\tB"}],
              "rows":[{"name":"Ex\"ample","cells":{"v":"one\ntwo"}}]}),
            )
            .unwrap();
            assert_eq!(
                multi.copy_text(Locale::EnUs),
                "Application\t\"A\tB\"\n\"Ex\"\"ample\"\t\"one\ntwo\""
            );
        })
    });
}

#[gpui::test]
fn plugin_back_restores_the_second_command_and_falls_back_when_removed(cx: &mut TestAppContext) {
    use crate::components::app_card::press_card_key;
    let ((store, host), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                let mut snap = snapshot();
                let mut sample = example();
                sample.package.manifest.id = "sample.two".into();
                sample.needs_configuration = vec!["route".into()];
                Arc::make_mut(&mut snap)
                    .plugins
                    .insert("sample.two".into(), sample);
                s.plugins = Some(snap);
                cx.notify();
            });
            let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
            ((store, host.clone()), Root::new(host, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let r = Reference {
        app_id: "org/repo".into(),
        language: "".into(),
        digest: "abc".into(),
        kind: Kind::Readme,
        release_id: None,
        tag: None,
    };
    store.update(&mut vcx, |s, cx| {
        s.open_modal(OpenModal::Plugins(Some(r)), cx)
    });
    draw(&mut vcx);
    let dialog = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
        ModalViewInstance::Plugins(dialog) => dialog.clone(),
        _ => panic!(),
    });
    dialog.update(&mut vcx, |d, cx| {
        d.verified = true;
        cx.notify()
    });
    draw(&mut vcx);
    for key in ["command-sample.two-echo", "back"] {
        let center = vcx.debug_bounds(key).unwrap().center();
        vcx.simulate_click(center, gpui::Modifiers::none());
        draw(&mut vcx);
    }
    press_card_key(&mut vcx, "enter");
    draw(&mut vcx);
    dialog.read_with(&vcx, |d, _| {
        assert!(matches!(&d.page,Page::Editor(e) if e.id=="sample.two"))
    });
    store.update(&mut vcx, |s, cx| {
        Arc::make_mut(s.plugins.as_mut().unwrap())
            .plugins
            .remove("sample.two");
        cx.notify();
    });
    draw(&mut vcx);
    vcx.update(|window, cx| assert!(dialog.read(cx).focus.is_focused(window)));
}

#[gpui::test]
fn discovery_and_installed_are_one_merged_entry_and_do_not_start_runtime(cx: &mut TestAppContext) {
    use yezi_core::services::plugins::{Offer, OfferAction, OfferIcon};
    let ((store, host), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            let mut snap = snapshot();
            let data = Arc::make_mut(&mut snap);
            let mut p = example();
            p.package.source = Source::Bundled;
            data.discovery.push(Offer {
                package: p.package.clone(),
                icon: OfferIcon::Languages,
                summary: "本地说明".into(),
                summary_en: Some("Summary".into()),
                action: OfferAction::Install,
            });
            data.plugins.clear();
            store.update(cx, |s, cx| {
                s.plugins = Some(snap);
                cx.notify();
            });
            let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
            ((store, host.clone()), Root::new(host, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(900.), px(720.)));
    store.update(&mut vcx, |s, cx| s.open_modal(OpenModal::Plugins(None), cx));
    draw(&mut vcx);
    let dialog = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
        ModalViewInstance::Plugins(d) => d.clone(),
        _ => panic!(),
    });
    let click = |vcx: &mut VisualTestContext, key: &'static str| {
        let point = vcx.debug_bounds(key).unwrap().center();
        vcx.simulate_click(point, gpui::Modifiers::none());
        draw(vcx);
    };
    assert!(vcx.debug_bounds("bundled-sample.one").is_some());
    assert!(vcx.debug_bounds("plugin-official").is_some());
    assert!(vcx.debug_bounds("plugin-settings").is_none());
    let discovery = vcx.debug_bounds("modal-shell").unwrap();
    click(&mut vcx, "segment-item-1");
    assert_eq!(
        discovery.size,
        vcx.debug_bounds("modal-shell").unwrap().size
    );
    assert!(vcx.debug_bounds("bundled-sample.one").is_none());
    assert!(vcx.debug_bounds("choose").is_some());
    dialog.update(&mut vcx, |d, cx| {
        d.receive(
            Ok(Reply::Setup(Setup {
                id: "sample.one".into(),
                generation: "first".into(),
                revision: 3,
            })),
            None,
        );
        cx.notify();
    });
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        data.revision += 1;
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("load-route").is_none());
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        let mut p = example();
        p.package.source = Source::Bundled;
        p.needs_configuration = vec!["route".into()];
        data.plugins.insert(p.package.manifest.id.clone(), p);
        data.discovery[0].action = OfferAction::Installed;
        data.revision += 1;
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("load-route").is_some());
    click(&mut vcx, "back");
    assert!(vcx.debug_bounds("plugin-settings").is_some());
    assert!(vcx.debug_bounds("bundled-sample.one").is_none());
    click(&mut vcx, "segment-item-0");
    assert!(vcx.debug_bounds("offer-settings-sample.one").is_some());
    assert!(vcx.debug_bounds("bundled-sample.one").is_none());
    assert!(store.read_with(&vcx, |s, _| s
        .plugins
        .as_ref()
        .unwrap()
        .runtime
        .pid
        .is_none()));
}
