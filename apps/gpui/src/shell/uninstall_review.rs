use crate::{
    i18n::{t, Locale},
    modals::modal_host::{cycle_modal_focus, ModalEscape, ModalFocusNext, ModalFocusPrev},
    stores::{library_store::ReviewPlan, AppStore},
    theme::YeziTheme,
};
use gpui::{div, prelude::*, px, Context, Entity, FocusHandle, WeakFocusHandle, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex, v_flex, Disableable as _,
};
use yezi_core::services::{CandidateKind, EvidenceState, LifecycleAction, UninstallOutcome};

pub(super) struct ReviewLayer {
    store: Entity<AppStore>,
    focus: FocusHandle,
    previous: Option<WeakFocusHandle>,
    current: Option<String>,
}

impl ReviewLayer {
    pub(super) fn new(
        store: Entity<AppStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_in(&store, window, |this, store, window, cx| {
            let front = store
                .read(cx)
                .library
                .uninstall_reviews
                .front()
                .filter(|_| !store.read(cx).has_blocking_modal())
                .map(|r| r.presentation_key().to_owned());
            if front.is_none() && this.current.is_none() {
                return;
            }
            if this.current != front {
                if this.current.is_none() {
                    this.previous = window.focused(cx).map(|f| f.downgrade());
                }
                if front.is_some() {
                    window.focus(&this.focus, cx);
                } else if let Some(prev) = this
                    .previous
                    .take()
                    .and_then(|p| p.upgrade())
                    .filter(|p| p.is_rendered(window))
                {
                    window.focus(&prev, cx);
                }
                this.current = front;
            }
            cx.notify()
        })
        .detach();
        let owner = store.clone();
        cx.on_release(move |_, cx| owner.update(cx, |s, cx| s.close_reviews(cx)))
            .detach();
        Self {
            store,
            focus: cx.focus_handle(),
            previous: None,
            current: None,
        }
    }

    fn respond(&self, token: &str, apply: bool, cx: &mut Context<Self>) {
        self.store.update(cx, |s, cx| {
            if !s.has_blocking_modal()
                && s.library
                    .uninstall_reviews
                    .front()
                    .is_some_and(|r| r.presentation_key() == token)
            {
                s.respond_uninstall(apply, cx)
            }
        });
    }
}

impl Render for ReviewLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let Some(review) = store
            .library
            .uninstall_reviews
            .front()
            .filter(|_| !store.has_blocking_modal())
        else {
            return div().absolute().into_any_element();
        };
        let locale = Locale::current(cx);
        let palette = &YeziTheme::global(cx).palette;
        let mut body = v_flex()
            .id("review-items")
            .min_h_0()
            .overflow_y_scroll()
            .gap_2();
        if let Some(notice) = review.removal_notice() {
            body = body.child(
                div()
                    .id("uninstall-warning")
                    .debug_selector(|| "uninstall-warning".into())
                    .text_color(palette.status_warning)
                    .child(notice.to_owned()),
            );
        }
        let mut submit = None;
        let mut requires_selection = false;
        if let Some(report) = &review.report {
            if !report.failed.is_empty() && matches!(review.plan, ReviewPlan::Removal(_)) {
                body = body.child(t(locale, "uninstall_review.retry"));
            }
            for (label, lines) in [
                ("uninstall_review.cleaned", &report.cleaned),
                ("uninstall_review.failed", &report.failed),
                ("uninstall_review.backups", &report.backups),
            ] {
                if !lines.is_empty() {
                    body = body.child(t(locale, label)).children(
                        lines
                            .iter()
                            .cloned()
                            .map(|line| div().text_sm().child(line)),
                    );
                }
            }
        } else {
            match &review.plan {
                ReviewPlan::Action {
                    target,
                    detail,
                    action,
                    continue_after_consent,
                    ..
                } => {
                    let (impact, confirm) = match action {
                        LifecycleAction::BindFile if *continue_after_consent => (
                            "uninstall_review.before_update",
                            "uninstall_review.continue_update",
                        ),
                        LifecycleAction::AllowRemoval if *continue_after_consent => (
                            "uninstall_review.before_uninstall",
                            "uninstall_review.continue_uninstall",
                        ),
                        LifecycleAction::BindFile => (
                            "uninstall_review.impact_bind_file",
                            "uninstall_review.confirm_bind_file",
                        ),
                        LifecycleAction::AllowRemoval => (
                            "uninstall_review.impact_allow_removal",
                            "uninstall_review.confirm_allow_removal",
                        ),
                        LifecycleAction::RevokeRemoval => (
                            "uninstall_review.impact_revoke_removal",
                            "uninstall_review.confirm_revoke_removal",
                        ),
                        LifecycleAction::PathAdd => (
                            "uninstall_review.impact_path_add",
                            "uninstall_review.confirm_path_add",
                        ),
                        LifecycleAction::PathRemove => (
                            "uninstall_review.impact_path_remove",
                            "uninstall_review.confirm_path_remove",
                        ),
                        LifecycleAction::Restore | LifecycleAction::DeleteBackup => {
                            ("uninstall_review.help", "uninstall_review.apply")
                        }
                    };
                    body = body
                        .child(t(locale, impact))
                        .child(target.clone())
                        .child(detail.clone());
                    submit = (!review.finished()).then_some(confirm);
                }
                ReviewPlan::Removal(UninstallOutcome::Confirm {
                    app_id,
                    source,
                    external_single_file,
                    target,
                    package,
                    purge,
                    token,
                    ..
                }) => {
                    if package.is_none() {
                        body = body.child(t(
                            locale,
                            if *external_single_file {
                                "uninstall_review.external_file_impact"
                            } else {
                                "uninstall_review.impact"
                            },
                        ));
                    }
                    body = body
                        .child(format!("{app_id} · {source}"))
                        .child(target.clone());
                    submit = Some(if package.is_some() {
                        "uninstall_review.remove"
                    } else {
                        "installed.confirm_uninstall"
                    });
                    if let Some(pkg) = package {
                        let old = token.clone();
                        body = body
                            .child(t(locale, "uninstall_review.deb"))
                            .child(pkg.clone())
                            .child(
                                Checkbox::new("review-purge")
                                    .checked(*purge)
                                    .disabled(review.busy)
                                    .label(t(locale, "uninstall_review.purge"))
                                    .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                        this.store
                                            .update(cx, |s, cx| s.change_purge(&old, *checked, cx))
                                    })),
                            );
                    }
                }
                ReviewPlan::Removal(UninstallOutcome::Done {
                    candidates,
                    warning,
                    items,
                    read_only,
                    ..
                }) => {
                    if !candidates.is_empty()
                        || !items.is_empty()
                        || !read_only.is_empty()
                        || warning.is_none()
                    {
                        body = body.child(t(locale, "uninstall_review.files"));
                    }
                    if candidates.is_empty() {
                        if read_only.is_empty() && items.is_empty() && warning.is_none() {
                            body = body.child(t(locale, "uninstall_review.empty"));
                        } else if !items.is_empty() || !read_only.is_empty() {
                            body = body
                                .child(t(locale, "uninstall_review.readonly"))
                                .children(read_only.iter().chain(items.iter()).cloned());
                        }
                    }
                    for candidate in candidates {
                        let id = candidate.id;
                        let kind = t(
                            locale,
                            match candidate.kind {
                                CandidateKind::File => "uninstall_review.file",
                                CandidateKind::Directory => "uninstall_review.directory",
                                CandidateKind::Registry => "uninstall_review.registry",
                            },
                        );
                        let status = t(
                            locale,
                            match candidate.evidence {
                                EvidenceState::Verified => "uninstall_review.verified",
                                EvidenceState::Possible => "uninstall_review.possible",
                                EvidenceState::Conflict => "uninstall_review.conflict",
                                EvidenceState::Blocked => "uninstall_review.blocked",
                            },
                        );
                        let size = candidate
                            .size_bytes
                            .map(crate::utils::app_helper::format_bytes)
                            .unwrap_or_default();
                        body = body.child(
                            div()
                                .text_sm()
                                .text_color(palette.text_secondary)
                                .child(format!("{kind} · {status} {size}")),
                        );
                        let token = review.token().to_string();
                        if candidate.can_clean {
                            submit = Some("uninstall_review.clean");
                            requires_selection = true;
                            body = body.child(
                                Checkbox::new(("uninstall-choice", id))
                                    .debug_selector(move || format!("review-item-{id}"))
                                    .checked(review.selected.contains(&id))
                                    .disabled(review.busy)
                                    .label(candidate.target.clone())
                                    .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                        this.store.update(cx, |s, cx| {
                                            if let Some(r) =
                                                s.library.uninstall_reviews.front_mut().filter(
                                                    |r| {
                                                        r.token() == token
                                                            && !r.busy
                                                            && r.report.is_none()
                                                    },
                                                )
                                            {
                                                if *checked {
                                                    r.selected.insert(id);
                                                } else {
                                                    r.selected.remove(&id);
                                                }
                                                cx.notify()
                                            }
                                        })
                                    })),
                            );
                        } else {
                            body = body.child(candidate.target.clone());
                        }
                        body = body.child(div().text_sm().child(candidate.reason.clone()));
                        if candidate.can_open {
                            let token = review.token().to_string();
                            body = body.child(
                                Button::new(("open-review", id))
                                    .label(t(locale, "uninstall_review.open"))
                                    .disabled(review.busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(g) =
                                            crate::app_runtime::YeziGlobal::try_global(cx)
                                        {
                                            let error = g
                                                .core
                                                .installer()
                                                .open_leftover_directory(&token, id)
                                                .err()
                                                .map(|e| e.to_string());
                                            this.store.update(cx, |s, cx| {
                                                if let Some(r) = s
                                                    .library
                                                    .uninstall_reviews
                                                    .front_mut()
                                                    .filter(|r| r.token() == token)
                                                {
                                                    r.error = error;
                                                    cx.notify();
                                                }
                                            });
                                        }
                                    })),
                            );
                        }
                    }
                }
                ReviewPlan::Removal(UninstallOutcome::NeedsReview { .. }) => {
                    body = body.child(t(locale, "uninstall_review.uncertain_help"));
                }
                ReviewPlan::Removal(UninstallOutcome::Cancelled) => (),
            }
        }
        let cancel = review.presentation_key().to_owned();
        let mut footer = h_flex().gap_2().justify_end().child(
            Button::new("review-cancel")
                .label(t(
                    locale,
                    if review.finished()
                        || matches!(
                            review.plan,
                            ReviewPlan::Removal(
                                UninstallOutcome::Done { .. }
                                    | UninstallOutcome::NeedsReview { .. }
                            )
                        )
                    {
                        "titlebar.close"
                    } else {
                        "common.cancel"
                    },
                ))
                .disabled(review.busy)
                .on_click(cx.listener(move |this, _, _, cx| this.respond(&cancel, false, cx))),
        );
        if let Some(label) = submit {
            let accept = review.presentation_key().to_owned();
            footer = footer.child(
                Button::new("review-confirm")
                    .debug_selector(|| "review-confirm".into())
                    .primary()
                    .label(t(locale, label))
                    .disabled(review.busy || (requires_selection && review.selected.is_empty()))
                    .on_click(cx.listener(move |this, _, _, cx| this.respond(&accept, true, cx))),
            );
        }
        let escape = review.presentation_key().to_owned();
        div()
            .id("uninstall-review")
            .debug_selector(|| "uninstall-review".into())
            .track_focus(&self.focus)
            .key_context("YeziModal")
            .on_action(cx.listener(move |this, _: &ModalEscape, _, cx| {
                cx.stop_propagation();
                this.respond(&escape, false, cx);
            }))
            .on_action(cx.listener(|this, _: &ModalFocusNext, window, cx| {
                cycle_modal_focus(&this.focus, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ModalFocusPrev, window, cx| {
                cycle_modal_focus(&this.focus, false, window, cx)
            }))
            .absolute()
            .inset_0()
            .occlude()
            .bg(palette.overlay_bg)
            .flex()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .w(px(560.))
                    .max_w_full()
                    .max_h(gpui::relative(0.85))
                    .p_5()
                    .gap_4()
                    .rounded_xl()
                    .bg(palette.bg_panel)
                    .text_color(palette.text_primary)
                    .child(div().text_lg().child(review.name.clone()))
                    .child(body)
                    .children(
                        review
                            .error
                            .clone()
                            .map(|e| div().text_color(palette.status_danger).child(e)),
                    )
                    .child(footer),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        shell::MainShellView,
        stores::{library_store::UninstallReview, OpenModal},
    };
    use gpui::{size, Modifiers, MouseButton, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::services::UninstallCandidate;

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    #[gpui::test]
    fn review_layer_traps_keys_over_detail_and_preserves_errors(cx: &mut TestAppContext) {
        let (store, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            crate::shell::titlebar::init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            crate::theme::init(cx);
            let store = AppStore::init(cx);
            let st = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let shell = cx.new(|cx| MainShellView::new(st, window, cx));
                    cx.new(|cx| Root::new(shell, window, cx))
                })
                .unwrap();
            (store, handle)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1240.), px(840.)));
        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "org/tool".into(),
                    force_refresh: false,
                },
                cx,
            )
        });
        draw(&mut vcx);
        let previous = vcx.update(|window, cx| window.focused(cx).unwrap());
        store.update(&mut vcx, |s, cx| {
            for name in ["a", "b"] {
                let mut item = UninstallReview::new(
                    name.into(),
                    name.into(),
                    ReviewPlan::Removal(UninstallOutcome::Done {
                        token: name.into(),
                        items: vec![],
                        read_only: vec![],
                        warning: (name == "a").then(|| "history write failed".into()),
                        candidates: vec![UninstallCandidate {
                            id: 7,
                            kind: CandidateKind::Directory,
                            target: "fixture".into(),
                            evidence: EvidenceState::Verified,
                            reason: "verified".into(),
                            size_bytes: Some(1),
                            can_clean: true,
                            can_open: false,
                        }],
                    }),
                );
                item.error = Some("cannot open".into());
                s.library.uninstall_reviews.push_back(item);
            }
            s.library.uninstall_reviews.push_back(UninstallReview::new(
                "uncertain".into(),
                "Uncertain".into(),
                ReviewPlan::Removal(UninstallOutcome::NeedsReview {
                    message: "unknown system outcome".into(),
                }),
            ));
            cx.notify();
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("uninstall-warning").is_some());
        let trap = vcx.update(|window, cx| window.focused(cx).unwrap());
        vcx.update(|window, _| assert!(!previous.is_focused(window)));
        for key in ["tab", "shift-tab", "ctrl-k"] {
            vcx.simulate_keystrokes(key);
            draw(&mut vcx);
            vcx.update(|window, cx| assert!(trap.contains_focused(window, cx), "{key} escaped"));
        }
        let point = vcx.debug_bounds("review-item-7").unwrap().center();
        vcx.simulate_mouse_down(point, MouseButton::Left, Modifiers::none());
        vcx.simulate_mouse_up(point, MouseButton::Left, Modifiers::none());
        store.update(&mut vcx, |_, cx| cx.notify());
        draw(&mut vcx);
        store.read_with(&vcx, |s, _| {
            let item = &s.library.uninstall_reviews[0];
            assert_eq!(item.error.as_deref(), Some("cannot open"));
            assert!(item.selected.contains(&7));
        });
        store.update(&mut vcx, |s, cx| {
            s.library.uninstall_reviews[0].report = Some(Default::default());
            cx.notify();
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("uninstall-warning").is_some());
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        store.read_with(&vcx, |s, _| {
            assert_eq!(s.navigation.modal_stack.len(), 1);
            let next = &s.library.uninstall_reviews[0];
            assert_eq!(next.id, "b");
            assert!(next.selected.is_empty());
        });
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        assert!(vcx.debug_bounds("uninstall-warning").is_some());
        assert!(vcx.debug_bounds("review-confirm").is_none());
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        vcx.update(|window, _| assert!(previous.is_focused(window)));
        store.read_with(&vcx, |s, _| {
            assert_eq!(s.navigation.modal_stack.len(), 1);
            assert!(s.library.uninstall_reviews.is_empty());
        });
    }
}
