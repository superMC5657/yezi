use crate::{
    i18n::{t, Locale},
    stores::AppStore,
    theme::YeziTheme,
};
use gpui::{div, prelude::*, px, Context, Entity, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, Disableable as _,
};
use yezi_core::services::UninstallOutcome;

pub(super) struct ReviewLayer {
    store: Entity<AppStore>,
    visible: bool,
    error: Option<String>,
}

impl ReviewLayer {
    pub(super) fn new(store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this, store, cx| {
            let visible = !store.read(cx).library.uninstall_reviews.is_empty();
            if visible || this.visible {
                cx.notify()
            }
            this.visible = visible;
            this.error = None;
        })
        .detach();
        Self {
            store,
            visible: false,
            error: None,
        }
    }
}

impl Render for ReviewLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(review) = self.store.read(cx).library.uninstall_reviews.front() else {
            return div().absolute().into_any_element();
        };
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let mut body = v_flex()
            .id("review-items")
            .min_h_0()
            .overflow_y_scroll()
            .gap_2();
        let deb = matches!(review.outcome, UninstallOutcome::ConfirmDeb { .. });
        if let Some(report) = &review.report {
            if !report.failed.is_empty() {
                body = body.child(t(locale, "uninstall_review.retry"))
            }
            for (label, lines) in [
                ("uninstall_review.cleaned", &report.cleaned),
                ("uninstall_review.failed", &report.failed),
                ("uninstall_review.backups", &report.backups),
            ] {
                if !lines.is_empty() {
                    body = body
                        .child(t(locale, label))
                        .children(lines.iter().cloned().map(|line| {
                            div()
                                .text_sm()
                                .text_color(palette.text_secondary)
                                .child(line)
                        }));
                }
            }
        } else {
            let choices = match &review.outcome {
                UninstallOutcome::ConfirmDeb { package, .. } => {
                    body = body
                        .child(t(locale, "uninstall_review.deb"))
                        .child(package.clone());
                    vec![t(locale, "uninstall_review.purge").to_owned()]
                }
                UninstallOutcome::Done {
                    items,
                    warning,
                    read_only,
                    ..
                } => {
                    body = body
                        .child(t(locale, "uninstall_review.files"))
                        .children(warning.clone());
                    if read_only.is_empty() && items.is_empty() && warning.is_none() {
                        body = body.child(t(locale, "uninstall_review.empty"))
                    }
                    if !read_only.is_empty() {
                        body = body.child(t(locale, "uninstall_review.readonly"));
                        for (i, path) in read_only.iter().enumerate() {
                            body = body.child(div().text_sm().child(path.clone()));
                            let dir = std::path::PathBuf::from(path);
                            if dir.is_absolute() {
                                body = body.child(
                                    Button::new(("open-review", i))
                                        .label(t(locale, "uninstall_review.open"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(g) =
                                                crate::app_runtime::YeziGlobal::try_global(cx)
                                            {
                                                this.error = g
                                                    .core
                                                    .installer()
                                                    .open_folder(&dir)
                                                    .err()
                                                    .map(|e| e.to_string());
                                                cx.notify()
                                            }
                                        })),
                                );
                            }
                        }
                        body = body.children(self.error.clone());
                    }
                    items.clone()
                }
                _ => vec![],
            };
            for (i, label) in choices.into_iter().enumerate() {
                let checked = review.selected.contains(&i);
                body = body.child(
                    h_flex()
                        .id(("uninstall-choice", i))
                        .gap_2()
                        .p_2()
                        .rounded_md()
                        .bg(if checked {
                            palette.bg_card_hover
                        } else {
                            palette.bg_card
                        })
                        .cursor_pointer()
                        .child(if checked { "☑" } else { "☐" })
                        .child(div().flex_1().min_w_0().child(label))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |s, cx| {
                                if let Some(r) = s.library.uninstall_reviews.front_mut() {
                                    if !r.busy && r.report.is_none() {
                                        if !r.selected.insert(i) {
                                            r.selected.remove(&i);
                                        }
                                        cx.notify()
                                    }
                                }
                            })
                        })),
                );
            }
        }
        let mut footer = h_flex().gap_2().justify_end().child(
            Button::new("review-cancel")
                .label(t(
                    locale,
                    if review.report.is_some() {
                        "titlebar.close"
                    } else {
                        "common.cancel"
                    },
                ))
                .disabled(review.busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.store
                        .update(cx, |s, cx| s.respond_uninstall(false, cx))
                })),
        );
        if review.report.is_none()
            && (deb
                || matches!(&review.outcome,UninstallOutcome::Done{items,..} if !items.is_empty()))
        {
            footer = footer.child(
                Button::new("review-confirm")
                    .primary()
                    .label(t(
                        locale,
                        if deb {
                            "uninstall_review.remove"
                        } else {
                            "uninstall_review.clean"
                        },
                    ))
                    .disabled(review.busy || (!deb && review.selected.is_empty()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |s, cx| s.respond_uninstall(true, cx))
                    })),
            );
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(palette.overlay_bg)
            .flex()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .w(px(520.))
                    .max_w_full()
                    .max_h(gpui::relative(0.85))
                    .p_5()
                    .gap_4()
                    .rounded_xl()
                    .bg(palette.bg_panel)
                    .text_color(palette.text_primary)
                    .child(div().text_lg().child(review.name.clone()))
                    .child(body)
                    .child(footer),
            )
            .into_any_element()
    }
}
