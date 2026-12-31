//! Commands above a text: consent, results in place of the text, and setup over it.
use super::*;
use crate::{
    components::{app_card::press_card_key, markdown_view::MarkdownDocument},
    views::plugins::text::{Check, Phase, TextCommands, TextSource},
};

struct Reading {
    commands: Entity<TextCommands>,
    host: Entity<ModalHost>,
}

impl Render for Reading {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(div().w_full().p(px(20.)).child(self.commands.clone()))
            .child(div().absolute().inset_0().child(self.host.clone()))
    }
}

struct Stage {
    store: Entity<AppStore>,
    commands: Entity<TextCommands>,
    host: Entity<ModalHost>,
}

fn source(kind: Kind) -> TextSource {
    TextSource {
        app_id: "org/repo".into(),
        kind,
        language: String::new(),
        release_id: None,
        tag: None,
        text: MarkdownDocument::from("# Original".to_owned()),
    }
}

/// A second plugin whose required setting is still empty.
fn incomplete() -> Installed {
    let mut p = example();
    p.package.manifest.id = "sample.two".into();
    p.needs_configuration = vec!["route".into()];
    p
}

fn stage(cx: &mut TestAppContext, plugins: Vec<Installed>) -> (Stage, VisualTestContext) {
    let (stage, handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            crate::window::init_components(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| {
                let mut snap = snapshot();
                Arc::make_mut(&mut snap).plugins = plugins
                    .into_iter()
                    .map(|p| (p.package.manifest.id.clone(), p))
                    .collect();
                s.plugins = Some(snap);
                cx.notify();
            });
            let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
            let commands = cx.new(|cx| TextCommands::new(store.clone(), cx));
            commands.update(cx, |c, cx| c.show(Some(source(Kind::Readme)), cx));
            let reading = cx.new(|_| Reading {
                commands: commands.clone(),
                host: host.clone(),
            });
            let stage = Stage {
                store,
                commands,
                host,
            };
            (stage, Root::new(reading, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(900.), px(900.)));
    draw(&mut vcx);
    (stage, vcx)
}

fn verify(stage: &Stage, vcx: &mut VisualTestContext) {
    stage.commands.update(vcx, |c, cx| {
        c.check = Check::Verified(readme());
        cx.notify();
    });
    draw(vcx);
}

fn reply(stage: &Stage, vcx: &mut VisualTestContext, reply: Result<Reply>) {
    stage
        .commands
        .update(vcx, |c, cx| c.receive(c.epoch, reply, cx));
    draw(vcx);
}

fn prompt() -> Prompt {
    Prompt {
        delivery: Default::default(),
        chat_provider: None,
        selection: vec![],
        permit: "test".into(),
        granted: false,
        repo: "org/repo".into(),
        account: "demo".into(),
        plugin: example(),
        command: "echo".into(),
    }
}

fn markdown(text: &str) -> Result<Reply> {
    Ok(Reply::Output(json!({"type":"markdown","content":text})))
}

fn shown(vcx: &mut VisualTestContext, key: &'static str) -> bool {
    vcx.debug_bounds(key).is_some()
}

fn setup_dialog(stage: &Stage, vcx: &VisualTestContext) -> Entity<PluginPanel> {
    stage
        .host
        .read_with(vcx, |h, _| match &h.stack().top().unwrap().view {
            ModalViewInstance::Plugins(dialog) => dialog.clone(),
            _ => panic!("plugin setup missing"),
        })
}

#[gpui::test]
fn commands_wait_for_the_original_and_for_consent(cx: &mut TestAppContext) {
    let (stage, mut vcx) = stage(cx, vec![example()]);
    // Nothing starts before the core has confirmed the text.
    click(&mut vcx, "command-sample.one-echo");
    assert!(stage.commands.read_with(&vcx, |c, _| c.run.is_none()));
    verify(&stage, &mut vcx);
    click(&mut vcx, "command-sample.one-echo");
    stage.commands.read_with(&vcx, |c, _| {
        assert!(matches!(c.run.as_ref().unwrap().phase, Phase::Preparing));
    });
    assert!(shown(&mut vcx, "cancel-run") && !shown(&mut vcx, "run"));

    reply(&stage, &mut vcx, Ok(Reply::Prompt(Box::new(prompt()))));
    for key in ["plugin-delivery", "access-duration", "run", "run-details"] {
        assert!(shown(&mut vcx, key), "{key}");
    }
    let cancel = vcx.debug_bounds("cancel-run").unwrap();
    let run = vcx.debug_bounds("run").unwrap();
    assert!(cancel.right() <= run.left() && cancel.center().y == run.center().y);
    assert!(!shown(&mut vcx, "plugin-run-details"));
    click(&mut vcx, "run-details");
    assert!(shown(&mut vcx, "plugin-run-details"));

    // A provider still under development is confirmed every time.
    let mut provider = example();
    provider.package.manifest = yezi_core::services::plugins::Manifest::parse(include_bytes!(
        "../../../../../../plugins/magpie/plugin.json"
    ))
    .unwrap();
    provider.package.source = Source::Development;
    let mut with_provider = prompt();
    with_provider.chat_provider = Some(provider);
    reply(&stage, &mut vcx, Ok(Reply::Prompt(Box::new(with_provider))));
    assert!(shown(&mut vcx, "plugin-chat-provider"));
    assert!(!shown(&mut vcx, "access-duration"));

    // Asking again never carries over a longer duration.
    for access in [Access::Session, Access::Always] {
        stage.commands.update(&mut vcx, |c, cx| {
            c.run.as_mut().unwrap().access = access;
            c.prepare(cx);
            assert_eq!(c.run.as_ref().unwrap().access, Access::Once);
        });
    }
}

#[gpui::test]
fn late_replies_and_revoked_plugins_leave_nothing_behind(cx: &mut TestAppContext) {
    let (stage, mut vcx) = stage(cx, vec![example()]);
    verify(&stage, &mut vcx);
    click(&mut vcx, "command-sample.one-echo");
    let old = stage.commands.read_with(&vcx, |c, _| c.epoch);
    assert!(stage.commands.read_with(&vcx, |c, _| c.request.is_some()));
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    stage.commands.update(&mut vcx, |c, cx| {
        assert!(c.run.is_none() && c.request.is_none());
        c.receive(old, markdown("late"), cx);
        assert!(c.run.is_none());
    });
    vcx.update(|window, cx| {
        assert!(stage.commands.read(cx).button.is_focused(window));
    });

    // A reply for the previous run must not reach the one opened after it.
    press_card_key(&mut vcx, "enter");
    draw(&mut vcx);
    stage.commands.update(&mut vcx, |c, cx| {
        c.receive(old, markdown("late"), cx);
        assert!(c.run.as_ref().unwrap().output.is_none());
    });

    for change in [
        (|p: &mut Installed| p.enabled = false) as fn(&mut Installed),
        |p| p.generation = "second".into(),
    ] {
        edit_snapshot(&mut vcx, &stage.store, |s| {
            s.plugins.insert("sample.one".into(), example());
        });
        stage.commands.update(&mut vcx, |c, cx| {
            c.show_result(json!({"type":"markdown","content":"kept"}), cx);
        });
        draw(&mut vcx);
        assert!(shown(&mut vcx, "plugin-output"));
        let ticket = stage.commands.read_with(&vcx, |c, _| c.epoch);
        edit_snapshot(&mut vcx, &stage.store, |s| {
            change(s.plugins.get_mut("sample.one").unwrap());
        });
        stage.commands.update(&mut vcx, |c, cx| {
            assert!(c.run.is_none() && !c.replaces());
            c.receive(ticket, markdown("late"), cx);
            assert!(c.run.is_none());
        });
    }
}

#[gpui::test]
fn a_result_takes_the_place_of_the_text_until_the_text_changes(cx: &mut TestAppContext) {
    let (stage, mut vcx) = stage(cx, vec![example()]);
    verify(&stage, &mut vcx);
    click(&mut vcx, "command-sample.one-echo");
    let hostile =
        "<script>not active</script> ![image](https://invalid.example/) [x](javascript:alert)";
    reply(&stage, &mut vcx, markdown(hostile));
    assert!(shown(&mut vcx, "plugin-output-body"));
    assert!(!shown(&mut vcx, "plugin-strip"));
    stage.commands.read_with(&vcx, |c, _| assert!(c.replaces()));
    click(&mut vcx, "copy");
    let copied = vcx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(copied, hostile);

    // The original comes back without losing the result.
    stage
        .commands
        .update(&mut vcx, |c, cx| c.show_original(true, cx));
    draw(&mut vcx);
    assert!(!shown(&mut vcx, "plugin-output-body"));
    stage
        .commands
        .read_with(&vcx, |c, _| assert!(!c.replaces()));
    stage
        .commands
        .update(&mut vcx, |c, cx| c.show_original(false, cx));
    draw(&mut vcx);

    // Running again asks again and keeps the old result until there is a new one.
    click(&mut vcx, "rerun");
    assert!(shown(&mut vcx, "plugin-strip") && shown(&mut vcx, "plugin-output-body"));
    reply(&stage, &mut vcx, Err(Error::Execution));
    assert!(shown(&mut vcx, "retry-run") && shown(&mut vcx, "plugin-output-body"));
    click(&mut vcx, "cancel-run");
    assert!(!shown(&mut vcx, "plugin-strip") && shown(&mut vcx, "plugin-output-body"));

    // The same text does not disturb the result. A text loaded again does.
    stage.commands.update(&mut vcx, |c, cx| {
        let same = c.source.clone();
        c.show(same, cx);
        assert!(c.replaces());
        c.show(Some(source(Kind::Readme)), cx);
        assert!(c.run.is_none() && matches!(c.check, Check::Idle));
    });

    // A table is shown together with the text.
    stage.commands.update(&mut vcx, |c, cx| {
        let table = json!({"type":"table","columns":[{"key":"v","title":"Version"}],
            "rows":[{"name":"Example","cells":{"v":null}}]});
        c.show_result(table, cx);
        assert!(!c.replaces());
    });
    draw(&mut vcx);
    assert!(shown(&mut vcx, "plugin-output-body"));
}

#[gpui::test]
fn setup_opens_over_the_text_and_returns_to_the_command(cx: &mut TestAppContext) {
    let (stage, mut vcx) = stage(cx, vec![example(), incomplete()]);
    verify(&stage, &mut vcx);
    click(&mut vcx, "command-sample.two-echo");
    let dialog = setup_dialog(&stage, &vcx);
    dialog.read_with(&vcx, |d, _| {
        assert!(matches!(&d.page, Page::Editor(e) if e.id == "sample.two"));
    });
    assert!(vcx.debug_bounds("save").is_none());
    click(&mut vcx, "done");
    assert!(stage.host.read_with(&vcx, |h, _| h.stack().is_empty()));
    vcx.update(|window, cx| {
        assert!(stage.commands.read(cx).button.is_focused(window));
    });
    press_card_key(&mut vcx, "enter");
    draw(&mut vcx);
    // The dialog has nothing left to set up once the plugin is gone.
    edit_snapshot(&mut vcx, &stage.store, |s| {
        s.plugins.remove("sample.two");
    });
    assert!(stage.host.read_with(&vcx, |h, _| h.stack().is_empty()));

    click(&mut vcx, "command-sample.one-echo");
    reply(&stage, &mut vcx, Err(Error::ProviderRequired));
    assert!(shown(&mut vcx, "plugin-strip"));
    click(&mut vcx, "chat-setup");
    let dialog = setup_dialog(&stage, &vcx);
    dialog.read_with(&vcx, |d, _| {
        assert!(d.setup == Some(PluginSetup::Providers) && matches!(d.page, Page::List));
    });
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(stage.host.read_with(&vcx, |h, _| h.stack().is_empty()));
    assert!(shown(&mut vcx, "command-sample.one-echo"));
}

#[gpui::test]
fn without_a_command_the_entry_leads_to_the_builtin_plugins(cx: &mut TestAppContext) {
    let (stage, mut vcx) = stage(cx, vec![example()]);
    stage
        .commands
        .update(&mut vcx, |c, cx| c.show(Some(source(Kind::Changelog)), cx));
    draw(&mut vcx);
    assert!(!shown(&mut vcx, "command-sample.one-echo"));
    click(&mut vcx, "plugin-entry");
    stage.store.read_with(&vcx, |s, _| {
        assert_eq!(s.current_view(), ViewType::Plugins);
        assert_eq!(
            s.navigation.view_focus,
            Some(crate::stores::ViewFocus::BuiltinPlugins)
        );
    });
}

#[gpui::test]
fn the_page_opens_on_the_builtin_plugins_when_asked(cx: &mut TestAppContext) {
    let (stage, mut vcx) = page(cx, Locale::ZhCn, Some(snapshot()), |_| {});
    shelf(&mut vcx, &stage.panel, Shelf::Installed);
    stage.store.update(&mut vcx, |s, cx| {
        s.navigation.view_focus = Some(crate::stores::ViewFocus::BuiltinPlugins);
        cx.notify();
    });
    draw(&mut vcx);
    stage.panel.read_with(&vcx, |p, _| {
        assert!(p.library.as_ref().unwrap().shelf == Shelf::Builtin);
    });
    stage
        .store
        .read_with(&vcx, |s, _| assert_eq!(s.navigation.view_focus, None));
}
