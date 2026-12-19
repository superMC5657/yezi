"""Plug the disposable warmed diagnostic into a signed archive, never the tracked worktree."""
from pathlib import Path
import sys
root = Path(sys.argv[1]).resolve()
assert str(root).startswith("/tmp/yezi-21-diag-") and not (root / ".git").exists()
gp = root / "apps/gpui/src"
def sub(path, before, after):
    file = gp / path
    orig = file.read_text()
    assert orig.count(before) == 1, (path, before)
    file.write_text(orig.replace(before, after, 1))
(gp / "modal_diagnostic.rs").write_bytes(Path(__file__).with_name("warmed_modal.rs").read_bytes())
with (gp / "main.rs").open("a") as main:
    main.write("\n#[cfg(test)]\nmod modal_diagnostic;\n")
settings = (gp / "views/settings/mod.rs").read_text()
if "No stored render projection" in settings:
    sub("views/settings/mod.rs",
        '                this.consume_navigation_focus(window, cx);\n                cx.notify();\n            }',
        '''                this.consume_navigation_focus(window, cx);
                #[cfg(test)]
                crate::frame_trace::count("21.settings_observe");
                #[cfg(test)]
                if crate::modal_diagnostic::skip_settings_notify() {
                    return;
                }
                #[cfg(test)]
                crate::frame_trace::count("21.settings_notify");
                cx.notify();
            }''')
else:
    sub("views/settings/mod.rs",
        '            this.consume_navigation_focus(window, cx);\n            cx.notify();\n        });',
        '''            this.consume_navigation_focus(window, cx);
            #[cfg(test)]
            crate::frame_trace::count("21.settings_observe");
            #[cfg(test)]
            if crate::modal_diagnostic::skip_settings_notify() {
                return;
            }
            #[cfg(test)]
            crate::frame_trace::count("21.settings_notify");
            cx.notify();
        });''')
up = gp / "views/settings/updates_rules.rs"
if "settings-update-frequency-" not in up.read_text():
    sub("views/settings/updates_rules.rs", "use crate::assets::YeziIcon;", "use crate::assets::YeziIcon;\nuse gpui::InteractiveElement as _;")
    sub("views/settings/updates_rules.rs", "        let card_body = v_flex()\n",
        '        let card_body = v_flex()\n            .debug_selector(|| format!("settings-update-frequency-{active_update_freq}"))\n')
sub("stores/app_store/navigation.rs",
    '''        self.navigation.push_modal(modal);
        cx.notify();''',
    '''        #[cfg(test)]
        let isolate = matches!(&modal, OpenModal::RulesManager) && crate::modal_diagnostic::isolate_modal();
        self.navigation.push_modal(modal);
        #[cfg(test)]
        if isolate {
            cx.emit(crate::modal_diagnostic::DiagnosticModalOnly);
            return;
        }
        cx.notify();''')
sub("stores/app_store/navigation.rs",
    '''        if closed.is_some() {
            cx.notify();
        }
        closed''',
    '''        #[cfg(test)]
        if matches!(&closed, Some(OpenModal::RulesManager)) && crate::modal_diagnostic::isolate_modal() {
            cx.emit(crate::modal_diagnostic::DiagnosticModalOnly);
            return closed;
        }
        if closed.is_some() {
            cx.notify();
        }
        closed''')
# The diagnostic narrow event calls the same ModalHost stack synchronization as a wide notify.
sub("modals/modal_host.rs", "    _subscription: Subscription,\n",
    "    _subscription: Subscription,\n    #[cfg(test)]\n    _modal_diagnostic: Subscription,\n")
sub("modals/modal_host.rs", "        let mut host = Self {\n",
    '''        #[cfg(test)]
        let modal_diagnostic = cx.subscribe_in(&app_store, window,
            |this, _, _: &crate::modal_diagnostic::DiagnosticModalOnly, window, cx| {
                let desired = &this.app_store.read(cx).navigation.modal_stack;
                if this.stack.entries().iter().map(|entry| &entry.spec).eq(desired) {
                    return;
                }
                crate::frame_trace::count("observe.modal");
                this.sync_stack(window, cx);
                cx.notify();
            });
        let mut host = Self {
''')
sub("modals/modal_host.rs", "            _subscription: subscription,\n",
    "            _subscription: subscription,\n            #[cfg(test)]\n            _modal_diagnostic: modal_diagnostic,\n")

# Optional same-ELF A/B: in one mode replay only the old shell's conditional
# cached child. The rest of the signed candidate, including Settings, stays fixed.
shell = gp / "shell/main_shell.rs"
if "Keep the host attached above content" in shell.read_text():
    sub("shell/main_shell.rs",
        '        let sidebar_width = self.sidebar.read(cx).width();\n',
        '''        let sidebar_width = self.sidebar.read(cx).width();
        #[cfg(test)]
        let attach_modal = !crate::modal_diagnostic::legacy_shell_slot()
            || self.app_store.read(cx).navigation.has_open_modal();
        #[cfg(not(test))]
        let attach_modal = true;
''')
    sub("shell/main_shell.rs",
        '''            .child(
                self.modal_host
                    .clone()
                    .cached(StyleRefinement::default().absolute().inset_0().size_full()),
            )''',
        '''            .when(attach_modal, |this| {
                this.child(
                    self.modal_host
                        .clone()
                        .cached(StyleRefinement::default().absolute().inset_0().size_full()),
                )
            })''')
