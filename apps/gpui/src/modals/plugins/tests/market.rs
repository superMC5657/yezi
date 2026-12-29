use super::*;
use yezi_core::services::plugins::{
    DownloadProgress, MarketNotice, MarketRestriction, MarketState, Offer, OfferAction, OfferIcon,
    Publication,
};

#[gpui::test]
fn live_market_search_update_progress_and_revoked_controls(cx: &mut TestAppContext) {
    let ((store, host), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            let mut state = snapshot();
            let data = Arc::make_mut(&mut state);
            let id = "sample.one";
            let current = data.plugins.get_mut(id).unwrap();
            current.package.source = Source::Market;
            current.package.manifest.publisher = "Publisher".into();
            let mut package = current.package.clone();
            package.digest = "upgrade".into();
            package.manifest.version = "1.2.0".into();
            data.discovery.push(Offer {
                package,
                icon: OfferIcon::Package,
                summary: "From trusted publisher".into(),
                summary_en: None,
                action: OfferAction::Update,
            });
            data.market.state = MarketState::Verified;
            data.market.sequence = Some(3);
            data.market.verified_at = Some(1_700_000_000);
            data.market.publications.insert(
                id.into(),
                Publication {
                    official: false,
                    notes: "More options".into(),
                    app: ">=0.4.2".into(),
                    target: "windows-x86_64".into(),
                    bytes: 400,
                },
            );
            data.market.notices.insert(
                "sample.restricted".into(),
                MarketNotice {
                    app: Some(">=0.4.2".into()),
                    target: Some("windows-x86_64".into()),
                    name: "Private assets".into(),
                    name_en: None,
                    publisher: "Example".into(),
                    version: "1.1.0".into(),
                    reason: Error::UnsupportedCapability,
                    api: 2,
                    requires: vec!["asset.write".into()],
                },
            );
            store.update(cx, |s, cx| {
                s.plugins = Some(state);
                cx.notify();
            });
            let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
            ((store, host.clone()), Root::new(host, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(880.), px(704.)));
    store.update(&mut vcx, |s, cx| s.open_modal(OpenModal::Plugins(None), cx));
    draw(&mut vcx);
    let dialog = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
        ModalViewInstance::Plugins(d) => d.clone(),
        _ => panic!(),
    });
    let click = |vcx: &mut VisualTestContext, id: &'static str| {
        let target = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id}"))
            .center();
        vcx.simulate_click(target, gpui::Modifiers::none());
        draw(vcx);
    };
    assert!(vcx.debug_bounds("plugin-official").is_none());
    for key in [
        "market-status",
        "market-refresh",
        "market-search",
        "market-blocked",
        "market-sample.one",
        "segment-item-2",
    ] {
        assert!(vcx.debug_bounds(key).is_some(), "{key}");
    }
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        let mut high = data.market.notices["sample.restricted"].clone();
        high.name = "Sample".into();
        high.version = "2.0.0".into();
        high.requires = vec!["library.personal".into()];
        data.market.notices.insert("sample.one".into(), high);
        data.revision += 1;
        cx.notify();
    });
    draw(&mut vcx);
    click(&mut vcx, "segment-item-2");
    assert!(vcx.debug_bounds("market-blocked").is_none());
    assert!(vcx.debug_bounds("market-alternate-requirements").is_some());
    assert!(vcx.debug_bounds("market-sample.one").is_some());
    click(&mut vcx, "segment-item-0");
    let search = |vcx: &mut VisualTestContext, text: &'static str| {
        vcx.update(|window, cx| {
            let input = dialog.read(cx).market_search.as_ref().unwrap().clone();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        });
        draw(vcx);
    };
    search(&mut vcx, "asset.write");
    assert!(vcx.debug_bounds("market-blocked").is_some());
    assert!(vcx.debug_bounds("market-sample.one").is_none());
    assert!(vcx.debug_bounds("badge-0").is_some());
    assert!(vcx.debug_bounds("badge-1").is_none());
    assert!(vcx.debug_bounds("segment-item-2").is_some());
    search(&mut vcx, "Publisher");
    assert!(vcx.debug_bounds("badge-1").is_some());
    assert!(vcx.debug_bounds("badge-0").is_none());
    assert!(vcx.debug_bounds("market-blocked").is_none());
    assert!(vcx.debug_bounds("market-sample.one").is_some());
    search(&mut vcx, "");
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        data.market.state = MarketState::Offline;
        data.market.error = Some(Error::Download);
        data.revision += 1;
        cx.notify();
    });
    dialog.update(&mut vcx, |d, cx| {
        d.market_job = Some(MarketJob::Refresh);
        d.receive(Err(Error::Download), None);
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("market-status").is_some());
    assert!(vcx.debug_bounds("plugin-operation-error").is_none());
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        data.market.state = MarketState::Verified;
        data.market.error = None;
        data.market.downloads.insert(
            "sample.one".into(),
            DownloadProgress {
                request: "progress".into(),
                received: 100,
                total: 400,
            },
        );
        data.revision += 1;
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("market-progress").is_some());
    assert!(vcx.debug_bounds("market-cancel-progress").is_some());
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        data.market.downloads.clear();
        data.market.installed.insert(
            "sample.one".into(),
            MarketRestriction {
                reason: Error::Revoked,
                blocked: true,
            },
        );
        data.discovery.clear();
        let item = data.plugins.get_mut("sample.one").unwrap();
        item.paused = Some("Revoked".into());
        item.enabled = false;
        data.revision += 1;
        cx.notify();
    });
    draw(&mut vcx);
    click(&mut vcx, "segment-item-1");
    assert!(vcx.debug_bounds("market-restricted").is_some());
    assert!(vcx.debug_bounds("resume").is_none());
    assert!(vcx.debug_bounds("plugin-settings").is_some());
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        let item = data.plugins.get_mut("sample.one").unwrap();
        item.previous = Some(example().package);
        item.paused = None;
        item.enabled = true;
        data.market.installed.clear();
        data.revision += 1;
        cx.notify();
    });
    draw(&mut vcx);
    click(&mut vcx, "plugin-settings");
    click(&mut vcx, "rollback");
    assert!(vcx.debug_bounds("rollback").is_some());
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        data.market
            .rollback
            .insert("sample.one".into(), Error::Revoked);
        data.revision += 1;
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("market-rollback-blocked").is_some());
    assert!(vcx.debug_bounds("rollback").is_none());
    assert!(vcx.debug_bounds("remove").is_some());
    click(&mut vcx, "back");
    dialog.update(&mut vcx, |d, cx| {
        let package = store.read(cx).plugins.as_ref().unwrap().plugins["sample.one"]
            .package
            .clone();
        d.request = Some("withdrawn".into());
        d.page = Page::Preview(Box::new(Preview {
            changes: vec![],
            token: "stale".into(),
            id: "sample.one".into(),
            package,
            current: None,
            settings: Default::default(),
        }));
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("install").is_none());
    assert!(vcx.debug_bounds("market-review-expired").is_some());
    dialog.update(&mut vcx, |d, cx| {
        d.busy = true;
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("cancel").is_none());
    crate::components::app_card::press_card_key(&mut vcx, "escape");
    draw(&mut vcx);
    assert!(dialog.read_with(&vcx, |d, _| d.busy && matches!(d.page, Page::Preview(_))));
    assert!(vcx.debug_bounds("modal-shell").is_some());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[gpui::test]
#[ignore = "Requires a signed loopback release after client freeze"]
fn fixed_market_packages(cx: &mut TestAppContext) {
    use crate::test_support::wait_until;
    use serde_json::Value;
    use yezi_core::{config::ReleaseChannel, services::plugins::fixtures::market::Lab};
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let runtime = crate::app_runtime::build_tokio_runtime().unwrap();
    let lab = Lab::open(
        dir.path(),
        runtime.handle().clone(),
        ReleaseChannel::Preview,
    );
    let core = lab.core.clone();
    let ((store, host, pump), handle) =
        crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            crate::window::init_components(cx);
            Locale::init(cx, Locale::ZhCn);
            YeziGlobal::init(cx, core.clone(), runtime.clone());
            crate::theme::init(cx);
            let pump = crate::app_runtime::spawn_core_event_pump(cx);
            let store = AppStore::init(cx);
            let host = cx.new(|cx| ModalHost::new(store.clone(), window, cx));
            ((store, host.clone(), pump), Root::new(host, window, cx))
        });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.simulate_resize(size(px(1024.), px(820.)));
    store.update(&mut vcx, |s, cx| s.open_modal(OpenModal::Plugins(None), cx));
    draw(&mut vcx);
    let dialog = host.read_with(&vcx, |h, _| match &h.stack().top().unwrap().view {
        ModalViewInstance::Plugins(dialog) => dialog.clone(),
        _ => panic!(),
    });
    let wait = |vcx: &mut VisualTestContext| {
        wait_until(vcx, |cx| {
            !dialog.read(cx).busy
                && store
                    .read(cx)
                    .plugins
                    .as_ref()
                    .is_some_and(|s| s.revision >= core.plugins.revision())
        });
        draw(vcx);
        assert_eq!(dialog.read_with(vcx, |d, _| d.error), None);
    };
    let click = |vcx: &mut VisualTestContext, key: &'static str| {
        let point = vcx
            .debug_bounds(key)
            .unwrap_or_else(|| panic!("missing {key}"))
            .center();
        vcx.simulate_click(point, gpui::Modifiers::none());
        wait(vcx);
    };
    wait(&mut vcx);
    lab.exercise(|payload| {
        wait(&mut vcx);
        let action: Action = serde_json::from_value(payload).unwrap();
        match action {
            Action::RefreshMarket => click(&mut vcx, "market-refresh"),
            Action::Download { id, digest, .. } => {
                click(&mut vcx, "segment-item-0");
                vcx.update(|window, cx| {
                    let input = dialog.read(cx).market_search.as_ref().unwrap().clone();
                    input.update(cx, |input, cx| input.set_value(id.clone(), window, cx));
                });
                draw(&mut vcx);
                click(&mut vcx, format!("market-{id}").leak());
                return dialog.read_with(&vcx, |d, _| {
                    let Page::Preview(p) = &d.page else {
                        panic!("expected market preview for {id}")
                    };
                    assert_eq!(p.package.digest, digest);
                    assert_eq!(p.package.source, Source::Market);
                    json!(p)
                });
            }
            Action::Install { token, enable } => {
                let empty = dialog.read_with(&vcx, |d, _| {
                    let Page::Preview(p) = &d.page else {
                        panic!("missing preview")
                    };
                    assert_eq!(token, p.token);
                    p.current.is_none()
                });
                if enable && empty {
                    click(&mut vcx, "plugin-start");
                }
                if !empty {
                    assert!(vcx.debug_bounds("plugin-changes").is_some());
                }
                click(&mut vcx, "install");
            }
            Action::Enable { id, enabled } => {
                vcx.update(|window, cx| {
                    let input = dialog.read(cx).market_search.as_ref().unwrap().clone();
                    input.update(cx, |input, cx| input.set_value(id.clone(), window, cx));
                });
                draw(&mut vcx);
                click(&mut vcx, "plugin-switch");
                assert_eq!(core.plugins.snapshot().plugins[&id].enabled, enabled);
                if enabled {
                    assert!(dialog.read_with(&vcx, |d, cx| d
                        .market_search
                        .as_ref()
                        .is_none_or(|q| q.read(cx).value().is_empty())));
                }
            }
            Action::Rollback { .. } => {
                click(&mut vcx, "plugin-settings");
                click(&mut vcx, "rollback");
                click(&mut vcx, "rollback");
            }
            Action::Remove { purge: true, .. } => {
                click(&mut vcx, "segment-item-1");
                click(&mut vcx, "plugin-settings");
                click(&mut vcx, "remove");
                click(&mut vcx, "purge");
            }
            Action::Snapshot => {
                return store.read_with(&vcx, |s, _| json!(s.plugins.as_deref().unwrap()))
            }
            other => return json!(runtime.block_on(core.plugins.dispatch(other)).unwrap()),
        }
        Value::Null
    });
    drop(pump);
    assert!(runtime.block_on(core.shutdown()));
}
