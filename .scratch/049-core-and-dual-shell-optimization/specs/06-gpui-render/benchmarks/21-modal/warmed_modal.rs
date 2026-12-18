//! Disposable overlay. All rendering/actions use the actual GPUI TestPlatform and app.
use crate::i18n::Locale;
use crate::shell::main_shell::MainShellView;
use crate::stores::{AppStore, OpenModal, UpdateFrequency, ViewType};
use crate::theme;
use gpui::{px, size, AppContext as _, TestAppContext, VisualTestContext};
use gpui_component::Root;
use serde_json::json;
use std::cell::Cell;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    SkipSettingsObserver,
    LegacyShellSlot,
    ModalOnly,
}

thread_local! { static MODE: Cell<Mode> = const { Cell::new(Mode::Normal) }; }
pub(crate) struct DiagnosticModalOnly;
impl gpui::EventEmitter<DiagnosticModalOnly> for AppStore {}

pub(crate) fn skip_settings_notify() -> bool {
    MODE.get() == Mode::SkipSettingsObserver
}

pub(crate) fn legacy_shell_slot() -> bool {
    MODE.get() == Mode::LegacyShellSlot
}

pub(crate) fn isolate_modal() -> bool {
    MODE.get() == Mode::ModalOnly
}

const KEYS: [&str; 9] = [
    "21.settings_observe",
    "21.settings_notify",
    "observe.content",
    "render.settings",
    "render.content",
    "observe.modal",
    "render.modal",
    "render.shell",
    "paint",
];

fn counts() -> [u64; KEYS.len()] {
    KEYS.map(crate::frame_trace::value)
}

fn draw(vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn phase(action: impl FnOnce()) -> serde_json::Value {
    let before = counts();
    let start = Instant::now();
    action();
    let ns = start.elapsed().as_nanos() as u64;
    let after = counts();
    json!({
        "ns": ns,
        "counts": (0..KEYS.len()).map(|i| after[i]-before[i]).collect::<Vec<_>>()
    })
}

#[gpui::test]
fn dot_049_warmed_modal_ab(cx: &mut TestAppContext) {
    let mode = match std::env::var("YEZI21_DIAG").as_deref() {
        Ok("normal") | Err(_) => Mode::Normal,
        Ok("skip-settings") => Mode::SkipSettingsObserver,
        Ok("legacy-shell") => Mode::LegacyShellSlot,
        Ok("modal-only") => Mode::ModalOnly,
        Ok(other) => panic!("unknown diagnostic mode {other}"),
    };
    MODE.set(mode);
    let ((store, shell), handle) =
        crate::window::test_window(cx, size(px(1280.0), px(860.0)), |window, cx| {
            gpui_component::init(cx);
            crate::shell::titlebar::init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let shell = cx.new(|cx| MainShellView::new(store.clone(), window, cx));
            ((store, shell.clone()), Root::new(shell, window, cx))
        });
    crate::frame_trace::enable_for_test();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    let host = cx.read(|cx| shell.read(cx).modal_host().clone());
    store.update(&mut vcx, |s, cx| {
        s.library.settings.update_frequency = UpdateFrequency::Startup;
        assert!(s.navigate(ViewType::Settings, cx));
    });
    draw(&mut vcx);
    assert!(vcx
        .debug_bounds("settings-update-frequency-startup")
        .is_some());

    let mut cycles = Vec::new();
    for cycle in 0..12 {
        let prior = vcx.update(|window, cx| window.focused(cx).unwrap());
        let open = phase(|| {
            store.update(&mut vcx, |s, cx| s.open_modal(OpenModal::RulesManager, cx));
            draw(&mut vcx);
        });
        let modal = cx.read(|cx| {
            let host = host.read(cx);
            assert_eq!(host.stack().len(), 1);
            host.stack().top().unwrap().focus_handle(cx)
        });
        assert!(vcx.update(|window, _| modal.is_rendered(window) && modal.is_focused(window)));
        let tab = phase(|| {
            vcx.simulate_keystrokes("tab");
            draw(&mut vcx);
        });
        assert!(vcx.update(|window, cx| modal.contains_focused(window, cx)));
        let escape = phase(|| {
            vcx.simulate_keystrokes("escape");
            draw(&mut vcx);
        });
        assert!(cx.read(|cx| host.read(cx).stack().is_empty()));
        assert!(vcx.update(|window, _| prior.is_focused(window) && !modal.is_rendered(window)));
        if cycle >= 4 {
            cycles.push(json!({"open": open, "tab": tab, "escape": escape}));
        }
    }

    // The closed overlay must still be inert; a deliberate host-only wake verifies attachment.
    let empty = phase(|| {
        host.update(&mut vcx, |host, cx| {
            assert!(host.stack().is_empty());
            cx.notify();
        });
        draw(&mut vcx);
    });
    let idle = phase(|| draw(&mut vcx));

    // A real AppStore settings projection change combined with opening the modal
    // must not be lost if its generic notify happens in the same effect batch.
    store.update(&mut vcx, |s, cx| {
        s.library.settings.update_frequency = UpdateFrequency::Manual;
        s.open_modal(OpenModal::RulesManager, cx);
        cx.notify();
    });
    draw(&mut vcx);
    assert!(vcx
        .debug_bounds("settings-update-frequency-manual")
        .is_some());
    assert!(vcx
        .debug_bounds("settings-update-frequency-startup")
        .is_none());
    vcx.simulate_keystrokes("escape");
    draw(&mut vcx);
    assert!(cx.read(|cx| host.read(cx).stack().is_empty()));
    let positive = phase(|| {
        store.update(&mut vcx, |s, cx| {
            s.library.settings.update_frequency = UpdateFrequency::Startup;
            cx.notify();
        });
        draw(&mut vcx);
    });
    assert!(vcx
        .debug_bounds("settings-update-frequency-startup")
        .is_some());
    assert!(vcx
        .debug_bounds("settings-update-frequency-manual")
        .is_none());

    println!(
        "YEZI21_MODAL_DIAGNOSTIC {}",
        json!({"keys": KEYS, "cycles": cycles, "empty_wake": empty, "idle": idle, "positive": positive})
    );
    MODE.set(Mode::Normal);
}
