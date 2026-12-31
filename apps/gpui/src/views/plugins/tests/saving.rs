//! Settings that save themselves, against a real core: refused changes, Escape, and leaving the
//! page or the dialog while a save is still running.
use super::*;
use crate::test_support::wait_until;
use yezi_core::runtime::{BootstrapOptions, CoreRuntime};

const ID: &str = "dev.yezi.openai";
const ERROR: &str = "plugin-operation-error";

struct Form {
    page: Staged,
    core: Arc<CoreRuntime>,
    vcx: VisualTestContext,
    // Dropped last: the core runs on it.
    _runtime: Arc<tokio::runtime::Runtime>,
    _dir: tempfile::TempDir,
}

fn long() -> String {
    "m".repeat(1025)
}

/// The settings of an enabled provider with a saved key.
fn form(cx: &mut TestAppContext) -> Form {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let runtime = crate::app_runtime::build_tokio_runtime().unwrap();
    let mut opts = BootstrapOptions::new(runtime.handle().clone());
    opts.data_dir = Some(dir.path().into());
    opts.background_tasks = false;
    opts.register_protocol = false;
    opts.init_logger = false;
    let core = CoreRuntime::bootstrap(opts).unwrap();
    let call = |action| runtime.block_on(core.plugins.dispatch(action)).unwrap();
    call(Action::Enable {
        id: ID.into(),
        enabled: true,
    });
    call(Action::ConfigureEndpoint {
        id: ID.into(),
        generation: core.plugins.snapshot().plugins[ID].generation.clone(),
        settings: [
            ("endpoint".into(), "https://first.example/v1".into()),
            ("model".into(), "original".into()),
        ]
        .into(),
        api_key: cfg!(windows).then(|| "fixture-key".to_owned().into()),
    });
    let state = Arc::new(core.plugins.snapshot());
    let (page, mut vcx) = page(cx, Locale::EnUs, Some(state), |cx| {
        YeziGlobal::init(cx, core.clone(), runtime.clone())
    });
    click(&mut vcx, &format!("plugin-open-{ID}"));
    Form {
        page,
        core,
        vcx,
        _runtime: runtime,
        _dir: dir,
    }
}

fn field(panel: &Entity<PluginPanel>, vcx: &VisualTestContext, key: &str) -> Entity<InputState> {
    panel.read_with(vcx, |p, _| {
        let Page::Editor(edit) = &p.page else {
            panic!("no settings")
        };
        match key {
            "key" => edit.key_field.clone().unwrap(),
            key => edit.fields[key].clone(),
        }
    })
}

fn text(panel: &Entity<PluginPanel>, vcx: &VisualTestContext, key: &str) -> String {
    field(panel, vcx, key).read_with(vcx, |f, _| f.value().to_string())
}

fn fill(panel: &Entity<PluginPanel>, vcx: &mut VisualTestContext, key: &str, value: &str) {
    let field = field(panel, vcx, key);
    vcx.update(|window, cx| {
        window.focus(&field.read(cx).focus_handle(cx), cx);
        field.update(cx, |f, cx| f.replace_all(value.to_owned(), window, cx));
    });
    draw(vcx);
}

fn settle(panel: &Entity<PluginPanel>, vcx: &mut VisualTestContext) {
    wait_until(vcx, |cx| {
        let panel = panel.read(cx);
        !panel.saves.running() && !panel.busy
    });
    draw(vcx);
}

impl Form {
    fn saved(&self, key: &str) -> String {
        let plugins = self.core.plugins.snapshot().plugins;
        plugins[ID].settings.get(key).cloned().unwrap_or_default()
    }

    fn enter(&mut self, value: &str) {
        fill(&self.page.panel, &mut self.vcx, "model", value);
        self.vcx.simulate_keystrokes("enter");
        settle(&self.page.panel, &mut self.vcx);
    }

    fn shows_error(&mut self) -> bool {
        self.vcx.debug_bounds(ERROR).is_some()
    }

    /// The same settings in the dialog that app details open.
    fn dialog(&mut self) -> Entity<PluginPanel> {
        self.page.store.update(&mut self.vcx, |s, cx| {
            s.navigate(ViewType::Home, cx);
            s.open_modal(OpenModal::PluginSetup(PluginSetup::Plugin(ID.into())), cx);
        });
        draw(&mut self.vcx);
        self.page.host.read_with(&self.vcx, |host, _| {
            match &host.stack().top().unwrap().view {
                ModalViewInstance::Plugins(dialog) => dialog.clone(),
                _ => panic!("plugin setup missing"),
            }
        })
    }

    fn open_dialogs(&self) -> usize {
        self.page
            .host
            .read_with(&self.vcx, |host, _| host.stack().len())
    }
}

#[gpui::test]
fn a_refused_change_stays_explained_until_its_own_setting_is_saved(cx: &mut TestAppContext) {
    let mut f = form(cx);
    f.enter(&long());
    assert!(f.shows_error());
    f.page.panel.update(&mut f.vcx, |p, cx| {
        p.commit("ai.default", "true".into(), cx)
    });
    settle(&f.page.panel, &mut f.vcx);
    assert_eq!(f.saved("ai.default"), "true");
    assert!(f.shows_error(), "another setting does not hide the reason");
    assert_eq!(text(&f.page.panel, &f.vcx, "model"), long());

    let store = f.page.store.clone();
    store.update(&mut f.vcx, |s, cx| s.navigate(ViewType::Home, cx));
    settle(&f.page.panel, &mut f.vcx);
    store.update(&mut f.vcx, |_, cx| cx.notify());
    draw(&mut f.vcx);
    store.update(&mut f.vcx, |s, cx| s.navigate(ViewType::Plugins, cx));
    draw(&mut f.vcx);
    assert!(f.shows_error(), "nor does a visit to another page");
    f.enter("corrected");
    assert!(!f.shows_error());
    assert_eq!(f.saved("model"), "corrected");
}

#[gpui::test]
fn escape_on_the_page_restores_the_saved_values(cx: &mut TestAppContext) {
    let mut f = form(cx);
    let panel = f.page.panel.clone();
    f.enter(&long());
    assert!(f.shows_error());
    f.vcx.simulate_keystrokes("escape");
    draw(&mut f.vcx);
    assert_eq!(text(&panel, &f.vcx, "model"), "original");
    assert!(!f.shows_error());
    let address = text(&panel, &f.vcx, "endpoint");
    for (key, value, saved) in [
        ("model", "dropped", "original"),
        ("endpoint", "https://second.example/v1", &*address),
        ("key", "fixture-dropped", ""),
    ] {
        fill(&panel, &mut f.vcx, key, value);
        f.vcx.simulate_keystrokes("escape");
        draw(&mut f.vcx);
        assert_eq!(text(&panel, &f.vcx, key), saved);
    }
    let revision = f.core.plugins.revision();
    click(&mut f.vcx, "plugin-back");
    settle(&panel, &mut f.vcx);
    assert_eq!(f.core.plugins.revision(), revision, "nothing was saved");
}

#[cfg(windows)]
#[gpui::test]
fn clearing_the_key_or_switching_the_plugin_keeps_what_is_typed(cx: &mut TestAppContext) {
    let mut f = form(cx);
    let panel = f.page.panel.clone();
    let address = "https://second.example/v1";
    fill(&panel, &mut f.vcx, "endpoint", address);
    click(&mut f.vcx, "test-models");
    settle(&panel, &mut f.vcx);
    assert!(
        f.shows_error(),
        "a new address needs a decision about the key"
    );
    click(&mut f.vcx, "plugin-clear-key");
    settle(&panel, &mut f.vcx);
    assert!(!f.core.plugins.snapshot().plugins[ID].has_api_key);
    assert!(!f.shows_error());
    assert_eq!(text(&panel, &f.vcx, "endpoint"), address);

    fill(&panel, &mut f.vcx, "key", "fixture-typed");
    for enabled in [false, true] {
        click(&mut f.vcx, "plugin-switch");
        settle(&panel, &mut f.vcx);
        let latest = f.core.plugins.snapshot();
        assert_eq!(latest.plugins[ID].enabled, enabled);
        let generation = latest.plugins[ID].generation.clone();
        f.page
            .store
            .update(&mut f.vcx, |s, cx| s.show_plugins(latest, cx));
        draw(&mut f.vcx);
        assert_eq!(text(&panel, &f.vcx, "endpoint"), address);
        assert_eq!(text(&panel, &f.vcx, "key"), "fixture-typed");
        panel.read_with(&f.vcx, |p, _| {
            assert_eq!(p.generation.as_ref().unwrap().1, generation)
        });
    }
}

#[gpui::test]
fn a_form_reopened_during_a_save_starts_with_the_new_value(cx: &mut TestAppContext) {
    let mut f = form(cx);
    let panel = f.page.panel.clone();
    let model = field(&panel, &f.vcx, "model");
    // One update, so the save cannot finish in between.
    f.vcx.update(|window, cx| {
        model.update(cx, |m, cx| m.replace_all("new".to_owned(), window, cx));
        panel.update(cx, |p, cx| {
            p.close_detail(window, cx);
            assert!(p.saves.running());
            p.open_detail(ID.into(), window, cx);
            p.edit(ID.into(), window, cx);
        });
    });
    assert_eq!(text(&panel, &f.vcx, "model"), "new");
    settle(&panel, &mut f.vcx);
    click(&mut f.vcx, "plugin-back");
    settle(&panel, &mut f.vcx);
    assert_eq!(
        f.saved("model"),
        "new",
        "leaving does not save the old text"
    );
}

#[gpui::test]
fn the_dialog_saves_before_it_closes_and_shows_a_refusal_once(cx: &mut TestAppContext) {
    let mut f = form(cx);
    let outside = gpui::point(px(5.), px(5.));
    for (value, backdrop) in [("done", false), ("backdrop", true)] {
        let dialog = f.dialog();
        let leave = |vcx: &mut VisualTestContext| {
            if backdrop {
                vcx.simulate_click(outside, gpui::Modifiers::none());
                draw(vcx);
            } else {
                click(vcx, "done");
            }
        };
        fill(&dialog, &mut f.vcx, "model", &long());
        leave(&mut f.vcx);
        settle(&dialog, &mut f.vcx);
        assert_eq!(f.open_dialogs(), 1, "the reason stays readable");
        assert!(f.shows_error());
        assert_eq!(text(&dialog, &f.vcx, "model"), long());
        leave(&mut f.vcx);
        settle(&dialog, &mut f.vcx);
        assert_eq!(f.open_dialogs(), 0, "leaving again gives the text up");

        let dialog = f.dialog();
        fill(&dialog, &mut f.vcx, "model", value);
        leave(&mut f.vcx);
        settle(&dialog, &mut f.vcx);
        assert_eq!(f.open_dialogs(), 0);
        assert_eq!(f.saved("model"), value);
    }
}

#[gpui::test]
fn escape_closes_the_dialog_without_saving(cx: &mut TestAppContext) {
    let mut f = form(cx);
    let dialog = f.dialog();
    let revision = f.core.plugins.revision();
    fill(&dialog, &mut f.vcx, "model", "dropped");
    f.vcx.simulate_keystrokes("escape");
    draw(&mut f.vcx);
    assert_eq!(f.open_dialogs(), 0);
    assert!(!dialog.read_with(&f.vcx, |d, _| d.saves.running()));
    assert_eq!(f.core.plugins.revision(), revision);
    assert_eq!(f.saved("model"), "original");
}

#[gpui::test]
fn a_change_that_stops_the_model_list_says_so(cx: &mut TestAppContext) {
    let mut f = form(cx);
    f.page.panel.update(&mut f.vcx, |p, cx| {
        p.receive(Err(Error::Cancelled), Some("other".into()));
        assert_eq!(p.error, None);
        p.receive(Err(Error::Cancelled), Some(MODEL_LIST.into()));
        assert_eq!(p.probe_error, Some(Error::Cancelled));
        cx.notify();
    });
    draw(&mut f.vcx);
    assert!(f.vcx.debug_bounds("test-models").is_some());
}
