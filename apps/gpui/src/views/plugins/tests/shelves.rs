use super::*;
use yezi_core::services::plugins::{MarketState, Offer, OfferAction, OfferIcon};

fn numbered(id: &str) -> Installed {
    let mut p = example();
    p.package.manifest.id = id.into();
    p.package.manifest.name = id.into();
    p
}

/// One market plugin installed at 1.0.0 with 2.0.0 on offer, and one bundled update.
fn updates() -> Arc<Snapshot> {
    let mut state = snapshot();
    let data = Arc::make_mut(&mut state);
    for (id, source) in [
        ("sample.one", Source::Market),
        ("sample.own", Source::Bundled),
    ] {
        let mut p = numbered(id);
        p.package.source = source;
        let mut package = p.package.clone();
        package.digest = "next".into();
        package.manifest.version = "2.0.0".into();
        data.plugins.insert(id.into(), p);
        data.discovery.push(Offer {
            package,
            icon: OfferIcon::Package,
            tone: 4,
            summary: "More".into(),
            summary_en: None,
            action: OfferAction::Update,
        });
    }
    data.updates = vec!["sample.one".into(), "sample.own".into()];
    data.shelves = Shelves {
        builtin: vec!["sample.own".into()],
        discover: vec!["sample.one".into()],
        installed: vec!["sample.one".into()],
    };
    data.market.state = MarketState::Verified;
    state
}

fn preview(token: &str) -> Box<Preview> {
    let mut package = example().package;
    package.source = Source::Market;
    package.digest = "next".into();
    Box::new(Preview {
        changes: vec![],
        token: token.into(),
        id: "sample.one".into(),
        package,
        current: Some(example()),
        settings: Default::default(),
    })
}

fn wait_for_download(panel: &mut PluginPanel, request: &str) {
    let library = panel.library.as_mut().unwrap();
    library.awaited = Some(request.into());
    library.downloads.insert(
        "sample.one".into(),
        library::Download {
            request: request.into(),
            digest: "next".into(),
            preview: None,
        },
    );
}

fn reviewing(host: &Entity<ModalHost>, vcx: &VisualTestContext) -> bool {
    host.read_with(vcx, |h, _| !h.stack().is_empty())
}

#[gpui::test]
fn tabs_mark_where_an_update_waits(cx: &mut TestAppContext) {
    let (Staged { store, panel, .. }, mut vcx) = page(cx, Locale::ZhCn, Some(updates()), |_| {});
    assert!(vcx.debug_bounds("segment-dot-0").is_some());
    assert!(vcx.debug_bounds("segment-dot-1").is_none());
    assert!(vcx.debug_bounds("segment-dot-2").is_some());
    assert!(vcx.debug_bounds("bundled-sample.own").is_some());
    assert!(vcx.debug_bounds("market-search").is_none());
    shelf(&mut vcx, &panel, Shelf::Installed);
    assert!(vcx.debug_bounds("market-sample.one").is_some());
    assert!(vcx.debug_bounds("market-search").is_some());
    edit_snapshot(&mut vcx, &store, |s| s.updates.clear());
    assert!(vcx.debug_bounds("segment-dot-0").is_none());
    assert!(vcx.debug_bounds("segment-dot-2").is_none());
}

#[gpui::test]
fn a_late_download_never_interrupts_and_is_not_repeated(cx: &mut TestAppContext) {
    let (
        Staged {
            store, panel, host, ..
        },
        mut vcx,
    ) = page(cx, Locale::ZhCn, Some(updates()), |_| {});
    shelf(&mut vcx, &panel, Shelf::Installed);
    panel.update(&mut vcx, |p, cx| {
        wait_for_download(p, "first");
        p.downloaded(
            "sample.one".into(),
            "first".into(),
            Ok(Reply::Preview(preview("a"))),
            cx,
        );
    });
    draw(&mut vcx);
    assert!(reviewing(&host, &vcx), "still on the page that asked");
    click(&mut vcx, "cancel-preview");
    assert!(!reviewing(&host, &vcx));

    panel.update(&mut vcx, |p, _| wait_for_download(p, "second"));
    store.update(&mut vcx, |s, cx| s.navigate(ViewType::Home, cx));
    draw(&mut vcx);
    edit_snapshot(&mut vcx, &store, |s| {
        s.market.reviews = vec!["second".into()]
    });
    panel.update(&mut vcx, |p, cx| {
        p.downloaded(
            "sample.one".into(),
            "second".into(),
            Ok(Reply::Preview(preview("b"))),
            cx,
        );
    });
    draw(&mut vcx);
    assert!(!reviewing(&host, &vcx), "the user has left");
    store.update(&mut vcx, |s, cx| s.navigate(ViewType::Plugins, cx));
    draw(&mut vcx);
    assert!(!reviewing(&host, &vcx));
    click(&mut vcx, "market-sample.one");
    assert!(reviewing(&host, &vcx));
    panel.read_with(&vcx, |p, _| {
        assert_eq!(review(p).token, "b");
        assert!(
            p.library.as_ref().unwrap().awaited.is_none(),
            "no second download"
        );
    });
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(!reviewing(&host, &vcx));
    assert!(panel.read_with(&vcx, |p, _| p.library.as_ref().unwrap().review.is_none()));

    edit_snapshot(&mut vcx, &store, |s| s.market.reviews.clear());
    panel.read_with(&vcx, |p, cx| {
        let s = p.store.read(cx).plugins.clone().unwrap();
        assert!(
            p.ready("sample.one", "next", &s).is_none(),
            "the core withdrew it"
        );
    });
    panel.update(&mut vcx, |p, cx| {
        wait_for_download(p, "third");
        p.downloaded(
            "sample.one".into(),
            "third".into(),
            Err(Error::Download),
            cx,
        );
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("plugin-operation-error").is_some());
    shelf(&mut vcx, &panel, Shelf::Discover);
    assert!(vcx.debug_bounds("plugin-operation-error").is_none());
}

#[gpui::test]
fn detail_returns_to_the_same_row_scroll_and_search(cx: &mut TestAppContext) {
    let mut state = snapshot();
    let data = Arc::make_mut(&mut state);
    let ids: Vec<String> = (10..60).map(|i| format!("sample.p{i}")).collect();
    data.plugins = ids.iter().map(|id| (id.clone(), numbered(id))).collect();
    data.shelves.installed = ids;
    let (Staged { panel, shell, .. }, mut vcx) = page(cx, Locale::EnUs, Some(state), |_| {});
    vcx.simulate_resize(size(px(1000.), px(700.)));
    shelf(&mut vcx, &panel, Shelf::Installed);
    search(&mut vcx, &panel, "sample.p");
    shell.update(&mut vcx, |s, cx| {
        s.set_scroll_y(600.);
        cx.notify();
    });
    draw(&mut vcx);
    click(&mut vcx, "plugin-open-sample.p25");
    assert!(vcx.debug_bounds("plugin-facts").is_some());
    assert_eq!(shell.read_with(&vcx, |s, _| s.current_scroll_y()), 0.);
    vcx.update(|window, cx| {
        let library = panel.read(cx).library.as_ref().unwrap();
        assert!(library.back_focus.is_focused(window));
    });
    crate::components::app_card::press_card_key(&mut vcx, "enter");
    for _ in 0..3 {
        draw(&mut vcx);
    }
    assert!(vcx.debug_bounds("plugin-facts").is_none());
    assert_eq!(shell.read_with(&vcx, |s, _| s.current_scroll_y()), 600.);
    vcx.update(|window, cx| assert!(panel.read(cx).command_focus.is_focused(window)));
    panel.read_with(&vcx, |p, cx| {
        let library = p.library.as_ref().unwrap();
        assert_eq!(library.search.read(cx).value(), "sample.p");
    });
    crate::components::app_card::press_card_key(&mut vcx, "enter");
    draw(&mut vcx);
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.detail().map(str::to_owned)),
        Some("sample.p25".into())
    );
}

#[gpui::test]
fn detail_follows_the_registration_it_shows(cx: &mut TestAppContext) {
    let (Staged { store, panel, .. }, mut vcx) = page(cx, Locale::ZhCn, Some(snapshot()), |_| {});
    shelf(&mut vcx, &panel, Shelf::Installed);
    click(&mut vcx, "plugin-open-sample.one");
    panel.update(&mut vcx, |p, cx| {
        p.busy = true;
        p.request = Some(request_id());
        p.library.as_mut().unwrap().confirm = Some(library::Confirm::Remove);
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("cancel").is_some());
    edit_snapshot(&mut vcx, &store, |s| {
        s.plugins.get_mut("sample.one").unwrap().generation = "second".into()
    });
    panel.read_with(&vcx, |p, _| {
        assert!(!p.busy && p.request.is_none(), "options of the old version");
        assert_eq!(p.generation.as_ref().unwrap().1, "second");
        assert!(p.library.as_ref().unwrap().confirm.is_none());
    });
    assert!(vcx.debug_bounds("load-route").is_some());
    edit_snapshot(&mut vcx, &store, |s| {
        s.plugins.clear();
        s.shelves.installed.clear();
    });
    assert!(panel.read_with(&vcx, |p, _| p.detail().is_none()));
    assert!(vcx.debug_bounds("segment-item-0").is_some());
}

#[gpui::test]
fn the_switch_installs_a_bundled_plugin_and_opens_its_settings(cx: &mut TestAppContext) {
    use crate::test_support::wait_until;
    use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let runtime = crate::app_runtime::build_tokio_runtime().unwrap();
    let mut opts = BootstrapOptions::new(runtime.handle().clone());
    opts.data_dir = Some(dir.path().into());
    opts.background_tasks = false;
    opts.register_protocol = false;
    opts.init_logger = false;
    let core = CoreRuntime::bootstrap(opts).unwrap();
    let mut pump = None;
    let state = Arc::new(core.plugins.snapshot());
    let id = "dev.yezi.openai";
    assert!(state.shelves.builtin.iter().any(|v| v == id) && state.plugins.is_empty());
    let (
        Staged {
            panel, host, store, ..
        },
        mut vcx,
    ) = page(cx, Locale::ZhCn, Some(state), |cx| {
        YeziGlobal::init(cx, core.clone(), runtime.clone());
        pump = Some(crate::app_runtime::spawn_core_event_pump(cx));
    });
    let sync = |vcx: &mut VisualTestContext| {
        wait_until(vcx, |cx| {
            !panel.read(cx).busy
                && store
                    .read(cx)
                    .plugins
                    .as_ref()
                    .is_some_and(|s| s.revision >= core.plugins.revision())
        });
        draw(vcx);
        assert_eq!(panel.read_with(vcx, |p, _| p.error), None);
    };
    // Every row has a switch of this name. The last one drawn is this provider's.
    click(&mut vcx, "plugin-switch");
    sync(&mut vcx);
    assert!(core.plugins.snapshot().plugins[id].enabled);
    assert!(
        !reviewing(&host, &vcx),
        "a bundled package needs no second confirmation"
    );
    assert!(core.plugins.snapshot().runtime.pid.is_none());
    assert_eq!(
        panel.read_with(&vcx, |p, _| p.detail().map(str::to_owned)),
        Some(id.into())
    );
    assert!(vcx.debug_bounds("test-models").is_some());

    let type_model = |vcx: &mut VisualTestContext, text: &str| {
        let field = panel.read_with(vcx, |p, _| {
            let Page::Editor(edit) = &p.page else {
                panic!("no settings")
            };
            edit.fields["model"].clone()
        });
        vcx.update(|window, cx| {
            field.update(cx, |f, cx| f.replace_all(text.to_owned(), window, cx))
        });
    };
    let leave_with = |vcx: &mut VisualTestContext, text: &str| {
        type_model(vcx, text);
        click(vcx, "plugin-back");
        wait_until(vcx, |cx| !panel.read(cx).saves.running());
        sync(vcx);
    };
    leave_with(&mut vcx, "typed");
    assert_eq!(
        core.plugins.snapshot().plugins[id].settings["model"],
        "typed",
        "leaving saves what was typed"
    );
    let open = format!("plugin-open-{id}");
    click(&mut vcx, &open);
    type_model(&mut vcx, "elsewhere");
    store.update(&mut vcx, |s, cx| s.navigate(ViewType::Home, cx));
    wait_until(&vcx, |cx| !panel.read(cx).saves.running());
    assert_eq!(
        core.plugins.snapshot().plugins[id].settings["model"],
        "elsewhere",
        "so does moving to another page"
    );
    store.update(&mut vcx, |s, cx| s.navigate(ViewType::Plugins, cx));
    sync(&mut vcx);
    leave_with(&mut vcx, &"m".repeat(1025));
    assert!(
        vcx.debug_bounds("plugin-operation-error").is_some(),
        "the list says that the change was not saved"
    );
    click(&mut vcx, &open);
    assert!(vcx.debug_bounds("plugin-operation-error").is_none());

    click(&mut vcx, "remove");
    assert!(
        vcx.debug_bounds("plugin-purge").is_none(),
        "clearing always removes the data"
    );
    click(&mut vcx, "remove-now");
    sync(&mut vcx);
    let after = core.plugins.snapshot();
    assert!(after.plugins.is_empty());
    assert!(after.shelves.builtin.iter().any(|v| v == id));
    assert!(vcx.debug_bounds("plugin-switch").is_some());
    assert!(vcx.debug_bounds("test-models").is_none());
    drop(pump);
    assert!(runtime.block_on(core.shutdown()));
}
