//! The command buttons above a text, the strip that asks before a run, and the result.
use super::confirmation::{context_line, disclosure, needs_consent_each_time, problem};
use super::management::{runtime_details, runtime_failure, secondary};
use super::page::{entry, mini_tile, tile, tone_color, warning};
use super::*;
use crate::{
    components::{
        settings_row::SettingsSelect, MarkdownView, SegmentedControl, SegmentedOption,
        SegmentedSize, StatusTag,
    },
    i18n::t_args,
    modals::modal_host::ModalEscape,
    theme::FONT_WEIGHT_SEMIBOLD,
};
use text::{Check, Phase, Refocus, Run, TextCommands};

fn button(
    cx: &Context<TextCommands>,
    id: &'static str,
    label: String,
    click: impl Fn(&mut TextCommands, &mut Context<TextCommands>) + 'static,
) -> ActionButton {
    ActionButton::new(id, label).on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        click(this, cx);
    }))
}

impl Focusable for TextCommands {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextCommands {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (Some(s), Some(kind)) = (
            self.store.read(cx).plugins.clone(),
            self.source.as_ref().map(|s| s.kind),
        ) else {
            return div();
        };
        self.move_focus(window, cx);
        let l = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let body = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.space(12.))
            .text_size(theme.typography.base)
            .text_color(theme.palette.text_primary);
        if self.available(&s).is_empty() {
            return body.items_start().child(
                button(cx, "plugin-entry", tr(l, "inline_empty"), |this, cx| {
                    this.open_plugins(cx)
                })
                .ghost()
                .icon(YeziIcon::Puzzle),
            );
        }
        body.child(self.buttons(&s, l, cx))
            .when_some(self.run.as_ref(), |body, run| {
                body.child(self.panel(run, kind, &s, l, cx))
            })
    }
}

impl TextCommands {
    fn move_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.focus.contains_focused(window, cx) || window.focused(cx).is_none();
        match self.refocus.take() {
            Some(Refocus::Open) => window.focus(&self.focus, cx),
            Some(Refocus::Step) if inside => window.focus(&self.focus, cx),
            Some(Refocus::Button) if inside => window.focus(&self.button, cx),
            _ => {}
        }
    }

    fn buttons(&self, s: &Snapshot, l: Locale, cx: &Context<Self>) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let commands = self.available(s);
        let verified = matches!(self.check, Check::Verified(_));
        let mut row = h_flex().w_full().flex_wrap().gap_2();
        for (id, p, c) in &commands {
            let owner = localized(l, &p.package.manifest.name, &p.package.manifest.name_en);
            let label = localized(l, &c.title, &c.title_en);
            let shared = commands.iter().any(|(other, _, o)| {
                (*other, &o.id) != (*id, &c.id) && localized(l, &o.title, &o.title_en) == label
            });
            let mut full = format!("{owner} · {label}");
            let mut text = if shared {
                full.clone()
            } else {
                label.to_owned()
            };
            if p.paused.is_some() {
                let state = format!(" · {}", tr(l, "fault"));
                full.push_str(&state);
                text.push_str(&state);
            }
            let entry = entry(s, id);
            let open = self
                .run
                .as_ref()
                .is_some_and(|run| run.id == **id && run.command == c.id);
            let origin = self
                .origin
                .as_ref()
                .is_some_and(|(i, command)| i == *id && *command == c.id);
            let target = ((*id).clone(), c.id.clone());
            row = row.child(
                ActionButton::new(SharedString::from(format!("command-{id}-{}", c.id)), text)
                    .icon(entry.icon())
                    .tile(tone_color(entry.tone(), theme))
                    .accessibility_label(full)
                    .tooltip(owner.to_owned())
                    .toggled(open)
                    .disabled(!verified || p.paused.is_some())
                    .map(|b| {
                        if origin {
                            b.track_focus(&self.button)
                        } else {
                            b
                        }
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        // Setup may open right away and return the focus to this button.
                        window.focus(&this.button, cx);
                        this.toggle(target.0.clone(), target.1.clone(), cx)
                    })),
            );
        }
        row.when(matches!(self.check, Check::Failed), |row| {
            row.child(secondary(theme, tr(l, "unverified")))
                .child(button(cx, "retry-check", tr(l, "retry"), |this, cx| {
                    this.recheck(cx)
                }))
        })
    }

    fn panel(
        &self,
        run: &Run,
        kind: Kind,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = YeziTheme::global(cx);
        let entry = entry(s, &run.id);
        let owner = entry.name(&run.id, l).to_owned();
        let title = entry
            .plugin
            .and_then(|p| {
                let mut commands = p.package.manifest.commands.iter();
                commands.find(|c| c.id == run.command)
            })
            .map_or(run.command.clone(), |c| {
                localized(l, &c.title, &c.title_en).to_owned()
            });
        v_flex()
            .id("plugin-inline")
            .debug_selector(|| "plugin-inline".into())
            .role(gpui::Role::Group)
            .aria_label(format!("{owner} · {title}"))
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ModalEscape, _, cx| this.dismiss(cx)))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.dismiss(cx);
                }
            }))
            .w_full()
            .min_w_0()
            .gap(theme.space(12.))
            .when(!matches!(run.phase, Phase::Done), |panel| {
                panel.child(self.strip(run, &entry, &title, kind, s, l, cx))
            })
            .when_some(run.output.as_ref(), |panel, output| {
                panel.child(self.output(run, output, &entry, &owner, &title, l, cx))
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn strip(
        &self,
        run: &Run,
        entry: &page::Entry,
        title: &str,
        kind: Kind,
        s: &Snapshot,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let paused = entry.plugin.is_some_and(|p| p.paused.is_some());
        let mut text = v_flex().flex_1().min_w(theme.space(200.)).gap(px(1.));
        let heading = |text: String| {
            div()
                .id("plugin-strip-heading")
                .role(gpui::Role::Status)
                .aria_label(text.clone())
                .font_weight(FONT_WEIGHT_SEMIBOLD)
                .child(text)
        };
        let mut actions = h_flex().flex_wrap().gap_2().ml_auto();
        let cancel = button(
            cx,
            "cancel-run",
            t(l, "common.cancel").into(),
            |this, cx| this.dismiss(cx),
        );
        let mut details = None;
        match &run.phase {
            Phase::Confirm(p) if !paused => {
                let m = &p.plugin.package.manifest;
                let place = super::kind(kind);
                let question = match &p.chat_provider {
                    Some(provider) => {
                        let m = &provider.package.manifest;
                        let name = localized(l, &m.name, &m.name_en);
                        t_args(l, &format!("plugins.send_{place}"), &[("name", name)])
                    }
                    None => {
                        let name = localized(l, &m.name, &m.name_en);
                        t_args(l, &format!("plugins.allow_{place}"), &[("name", name)])
                    }
                };
                let to = &p.delivery;
                let hosts = if to.hosts.is_empty() {
                    tr(l, "dest_none")
                } else {
                    to.hosts.join(", ")
                };
                let line = [
                    Some(hosts),
                    to.model.clone(),
                    to.forwarding.then(|| tr(l, "forward")),
                    to.paid.then(|| tr(l, "paid")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                text = text.child(heading(question)).child(
                    secondary(theme, line)
                        .debug_selector(|| "plugin-delivery".into())
                        .text_size(theme.typography.sm),
                );
                let every_time = needs_consent_each_time(p);
                actions = actions.child(
                    button(cx, "run-details", tr(l, "details"), |this, cx| {
                        if let Some(run) = &mut this.run {
                            run.expanded = !run.expanded;
                            cx.notify();
                        }
                    })
                    .ghost()
                    .toggled(run.expanded)
                    .trailing_icon(if run.expanded {
                        YeziIcon::ChevronUp
                    } else {
                        YeziIcon::ChevronDown
                    }),
                );
                if !p.granted && !every_time {
                    let choices = [Access::Once, Access::Session, Access::Always]
                        .into_iter()
                        .map(|a| (a, tr(l, duration(a)).into(), None))
                        .collect();
                    actions = actions.child(SettingsSelect::new(
                        "access-duration",
                        tr(l, "access"),
                        run.access,
                        choices,
                        cx.listener(|this, access: &Access, _, cx| {
                            if let Some(run) = &mut this.run {
                                run.access = *access;
                                cx.notify();
                            }
                        }),
                    ));
                }
                let permit = p.permit.clone();
                let label = tr(l, if p.granted { "granted" } else { "run" });
                actions = actions.child(cancel).child(
                    button(cx, "run", label, move |this, cx| {
                        this.start(permit.clone(), cx)
                    })
                    .primary()
                    .disabled(s.runtime.state == RuntimeState::Unsupported),
                );
                details = if run.expanded {
                    let reference = match &self.check {
                        Check::Verified(reference) => Some(reference),
                        _ => None,
                    };
                    Some(
                        v_flex()
                            .debug_selector(|| "plugin-run-details".into())
                            .w_full()
                            .gap(theme.space(10.))
                            .pt(theme.space(12.))
                            .border_t_1()
                            .border_color(theme.palette.border_subtle)
                            .child(secondary(theme, context_line(p, reference, l)))
                            .child(disclosure(p, l, cx)),
                    )
                } else {
                    (run.access != Access::Once).then(|| secondary(theme, tr(l, "scope")))
                };
            }
            Phase::Failed(_) | Phase::Confirm(_) | Phase::Preparing | Phase::Running if paused => {
                text = text
                    .child(heading(title.to_owned()))
                    .child(warning(theme, tr(l, "fault")));
                let id = run.id.clone();
                actions = actions.child(cancel).child(button(
                    cx,
                    "resume",
                    tr(l, "resume"),
                    move |this, cx| this.resume(id.clone(), cx),
                ));
            }
            Phase::Failed(error) => {
                let error = *error;
                text = text.child(heading(title.to_owned()));
                if runtime_failure(s) != Some(error) || s.runtime.state == RuntimeState::Ready {
                    text = text.child(problem(error, false, l, theme));
                }
                let id = run.id.clone();
                let setup = match error {
                    Error::ProviderRequired => Some((PluginSetup::Providers, "connect")),
                    Error::ConfigurationRequired => Some((PluginSetup::Plugin(id), "configure")),
                    _ => None,
                };
                actions = actions
                    .child(cancel)
                    .when_some(setup, |row, (setup, label)| {
                        row.child(button(cx, "chat-setup", tr(l, label), move |this, cx| {
                            this.set_up(setup.clone(), cx)
                        }))
                    })
                    .child(button(cx, "retry-run", tr(l, "retry"), |this, cx| {
                        this.prepare(cx)
                    }));
            }
            _ => {
                let state = if matches!(run.phase, Phase::Running) {
                    let running = t_args(l, "plugins.running", &[("name", title)]);
                    format!("{running} {}", tr(l, "cancel_note"))
                } else {
                    tr(l, "busy")
                };
                text = text.child(heading(state));
                actions = actions.child(cancel);
            }
        }
        v_flex()
            .debug_selector(|| "plugin-strip".into())
            .w_full()
            .min_w_0()
            .gap(theme.space(10.))
            .px(theme.space(14.))
            .py(theme.space(12.))
            .rounded(theme.radii.lg)
            .bg(theme.palette.bg_fill_control)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap(theme.space(12.))
                    .child(tile(entry, false, false, theme))
                    .child(text)
                    .child(actions),
            )
            .when(s.runtime.state != RuntimeState::Ready, |strip| {
                strip.child(runtime_details(s, l, None, cx))
            })
            .children(details)
    }

    #[allow(clippy::too_many_arguments)]
    fn output(
        &self,
        run: &Run,
        output: &Output,
        entry: &page::Entry,
        owner: &str,
        title: &str,
        l: Locale,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let theme = YeziTheme::global(cx);
        let markdown = matches!(output, Output::Markdown { .. });
        let done = t_args(l, "plugins.result_done", &[("name", title)]);
        let mut header = h_flex()
            .id("plugin-output-header")
            .role(gpui::Role::Status)
            .aria_label(done)
            .w_full()
            .flex_wrap()
            .gap_2()
            .child(mini_tile(entry, theme))
            .child(
                div()
                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                    .child(owner.to_owned()),
            )
            .child(StatusTag::new(tr(l, "generated")));
        if markdown {
            header = header.child(
                SegmentedControl::new(
                    "plugin-output-view",
                    run.original,
                    vec![
                        SegmentedOption::new(false, tr(l, "view_result")),
                        SegmentedOption::new(true, tr(l, "example_source")),
                    ],
                    cx.listener(|this, original: &bool, _, cx| {
                        if let Some(run) = &mut this.run {
                            run.original = *original;
                            cx.notify();
                        }
                    }),
                )
                .size(SegmentedSize::Compact),
            );
        }
        let copied = self.copied.is(&());
        let header = header.child(
            h_flex()
                .gap_1()
                .ml_auto()
                .child(
                    button(cx, "copy", tr(l, "copy"), move |this, cx| {
                        let output = this.run.as_ref().and_then(|run| run.output.as_ref());
                        if let Some(text) = output.map(|o| o.copy_text(l)) {
                            CopyMark::copy(this, |d| &mut d.copied, (), text, cx);
                        }
                    })
                    .ghost()
                    .copy(copied, l),
                )
                .when(matches!(run.phase, Phase::Done), |row| {
                    row.child(
                        button(cx, "rerun", tr(l, "rerun"), |this, cx| this.prepare(cx))
                            .ghost()
                            .icon(YeziIcon::RefreshCw),
                    )
                })
                .child(
                    button(
                        cx,
                        "collapse",
                        t(l, "common.collapse").into(),
                        |this, cx| this.close(cx),
                    )
                    .ghost(),
                ),
        );
        let content = match output {
            Output::Markdown { .. } if run.original => None,
            Output::Markdown { content } => Some(
                MarkdownView::new("plugin-result", content.clone())
                    .readme_layout()
                    .into_any_element(),
            ),
            Output::Text { content } => {
                Some(selectable_text("plugin-output-text", content).into_any_element())
            }
            Output::Table { .. } => Some(output.table(l, cx).into_any_element()),
        };
        let limit = self.max_height.map(px);
        v_flex()
            .debug_selector(|| "plugin-output".into())
            .w_full()
            .min_w_0()
            .gap_2()
            .when(!markdown, |panel| {
                panel
                    .px(theme.space(16.))
                    .py(theme.space(12.))
                    .rounded(theme.radii.lg)
                    .bg(theme.palette.bg_fill_control)
            })
            .child(header)
            .when_some(content, |panel, content| {
                panel.child(
                    div()
                        .id("plugin-output-body")
                        .debug_selector(|| "plugin-output-body".into())
                        .w_full()
                        .min_w_0()
                        .line_height(gpui::relative(1.65))
                        .when_some(limit, |body, height| body.max_h(height).overflow_y_scroll())
                        .child(content),
                )
            })
    }
}
