use super::*;
use yezi_core::services::plugins::{
    DownloadProgress, MarketNotice, MarketRestriction, MarketState, Offer, OfferAction, OfferIcon,
    Publication,
};

#[gpui::test]
fn live_market_search_update_progress_and_revoked_controls(cx: &mut TestAppContext) {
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
        tone: 0,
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
    data.updates = vec![id.into()];
    data.shelves.discover = vec![id.into(), "sample.restricted".into()];
    let (Staged { store, panel, .. }, mut vcx) = page(cx, Locale::EnUs, Some(state), |_| {});
    let dialog = panel;
    assert!(vcx.debug_bounds("segment-dot-0").is_none());
    assert!(vcx.debug_bounds("segment-dot-2").is_some());
    click(&mut vcx, "segment-item-1");
    assert!(vcx.debug_bounds("plugin-official").is_none());
    for key in [
        "market-status",
        "market-refresh",
        "market-search",
        "market-blocked",
        "market-sample.one",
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
    assert!(vcx.debug_bounds("market-alternate-requirements").is_some());
    shelf(&mut vcx, &dialog, Shelf::Installed);
    assert!(vcx.debug_bounds("market-blocked").is_none());
    assert!(vcx.debug_bounds("market-sample.one").is_some());
    shelf(&mut vcx, &dialog, Shelf::Discover);
    search(&mut vcx, &dialog, "asset.write");
    assert!(vcx.debug_bounds("market-blocked").is_some());
    assert!(vcx.debug_bounds("market-sample.one").is_none());
    assert!(vcx.debug_bounds("badge-0").is_some());
    search(&mut vcx, &dialog, "Publisher");
    assert!(vcx.debug_bounds("market-blocked").is_none());
    assert!(vcx.debug_bounds("market-sample.one").is_some());
    search(&mut vcx, &dialog, "");
    store.update(&mut vcx, |s, cx| {
        let data = Arc::make_mut(s.plugins.as_mut().unwrap());
        data.market.state = MarketState::Offline;
        data.market.error = Some(Error::Download);
        data.revision += 1;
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
    shelf(&mut vcx, &dialog, Shelf::Installed);
    assert!(vcx.debug_bounds("market-restricted").is_some());
    assert!(vcx.debug_bounds("resume").is_none());
    assert!(vcx.debug_bounds("plugin-settings-sample.one").is_some());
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
    click(&mut vcx, "plugin-settings-sample.one");
    click(&mut vcx, "rollback");
    assert!(vcx.debug_bounds("rollback-now").is_some());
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
    assert!(vcx.debug_bounds("rollback-now").is_none());
    assert!(vcx.debug_bounds("remove").is_some());
    click(&mut vcx, "plugin-back");
    dialog.update(&mut vcx, |d, cx| {
        let package = store.read(cx).plugins.as_ref().unwrap().plugins["sample.one"]
            .package
            .clone();
        d.library.as_mut().unwrap().review = Some(library::Review {
            preview: Box::new(Preview {
                changes: vec![],
                token: "stale".into(),
                id: "sample.one".into(),
                package,
                current: None,
                settings: Default::default(),
            }),
            request: Some("withdrawn".into()),
            committing: false,
        });
        d.sync_review(cx);
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("install").is_none());
    assert!(vcx.debug_bounds("market-review-expired").is_some());
    dialog.update(&mut vcx, |d, cx| {
        d.library
            .as_mut()
            .unwrap()
            .review
            .as_mut()
            .unwrap()
            .committing = true;
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx.debug_bounds("cancel-preview").is_none());
    crate::components::app_card::press_card_key(&mut vcx, "escape");
    draw(&mut vcx);
    dialog.read_with(&vcx, |d, _| assert_eq!(review(d).token, "stale"));
    assert!(vcx.debug_bounds("modal-shell").is_some());
    // Without required settings there is no setup step, and the dialog still has to go away.
    dialog.update(&mut vcx, |d, cx| {
        d.receive(Ok(Reply::Done), None);
        d.sync_review(cx);
        cx.notify();
    });
    draw(&mut vcx);
    assert!(dialog.read_with(&vcx, |d, _| d.library.as_ref().unwrap().review.is_none()));
    assert!(vcx.debug_bounds("modal-shell").is_none());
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
    let mut pump = None;
    let (Staged { store, panel, .. }, mut vcx) = page(cx, Locale::ZhCn, None, |cx| {
        YeziGlobal::init(cx, core.clone(), runtime.clone());
        pump = Some(crate::app_runtime::spawn_core_event_pump(cx));
    });
    let dialog = panel;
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
    let click = |vcx: &mut VisualTestContext, key: &str| {
        click(vcx, key);
        wait(vcx);
    };
    let leave = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            dialog.update(cx, |d, cx| {
                if d.detail().is_some() {
                    d.close_detail(window, cx);
                }
            })
        });
        draw(vcx);
    };
    wait(&mut vcx);
    lab.exercise(|payload| {
        wait(&mut vcx);
        let action: Action = serde_json::from_value(payload).unwrap();
        match action {
            Action::RefreshMarket => {
                leave(&mut vcx);
                shelf(&mut vcx, &dialog, Shelf::Discover);
                let before = core.plugins.revision();
                click(&mut vcx, "market-refresh");
                // The page stays usable while the index is fetched, so only the snapshot tells.
                wait_until(&vcx, |cx| {
                    let s = store.read(cx).plugins.as_ref().unwrap();
                    s.revision > before && !s.market.refreshing
                });
                wait(&mut vcx);
            }
            Action::Download { id, digest, .. } => {
                leave(&mut vcx);
                shelf(&mut vcx, &dialog, Shelf::Discover);
                search(&mut vcx, &dialog, &id);
                click(&mut vcx, &format!("market-{id}"));
                wait_until(&vcx, |cx| {
                    dialog.read(cx).library.as_ref().unwrap().review.is_some()
                });
                draw(&mut vcx);
                return dialog.read_with(&vcx, |d, _| {
                    let p = review(d);
                    assert_eq!(p.package.digest, digest);
                    assert_eq!(p.package.source, Source::Market);
                    json!(p)
                });
            }
            Action::Install { token, enable } => {
                let empty = dialog.read_with(&vcx, |d, _| {
                    let p = review(d);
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
                leave(&mut vcx);
                shelf(&mut vcx, &dialog, Shelf::Installed);
                search(&mut vcx, &dialog, &id);
                click(&mut vcx, "plugin-switch");
                assert_eq!(core.plugins.snapshot().plugins[&id].enabled, enabled);
            }
            Action::Rollback { id } => {
                leave(&mut vcx);
                shelf(&mut vcx, &dialog, Shelf::Installed);
                click(&mut vcx, &format!("plugin-settings-{id}"));
                click(&mut vcx, "rollback");
                click(&mut vcx, "rollback-now");
            }
            Action::Remove { id, purge: true } => {
                leave(&mut vcx);
                shelf(&mut vcx, &dialog, Shelf::Installed);
                click(&mut vcx, &format!("plugin-settings-{id}"));
                click(&mut vcx, "remove");
                click(&mut vcx, "plugin-purge");
                click(&mut vcx, "remove-now");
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
