use super::*;
use crate::stores::library_store::UninstallReview;
use gpui_component::Disableable;
use yezi_core::services::UninstallHistory;

#[derive(Default)]
pub(super) struct Panel {
    rows: Option<Vec<UninstallHistory>>,
    confirm: Option<String>,
    busy: bool,
    error: Option<String>,
}

impl StorageSection {
    fn history_action(&mut self, row: Option<UninstallHistory>, cx: &mut Context<Self>) {
        if self.history.busy {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.history.error = None;
        self.history.confirm = None;
        self.history.busy = true;
        cx.notify();
        spawn_core(
            cx,
            async move {
                let api = core.installer();
                let mut review = None;
                if let Some(r) = row {
                    if r.backup.is_some() {
                        api.restore_registry_backup(r.id).await?;
                    } else {
                        let outcome = api.rescan_leftovers(r.id).await?;
                        review = Some(UninstallReview {
                            id: r.app_id,
                            name: r.name,
                            outcome,
                            selected: Default::default(),
                            busy: false,
                            report: None,
                        });
                    }
                }
                Ok::<_, yezi_core::AppError>((api.uninstall_history()?, review))
            },
            |this, result, cx| {
                this.history.busy = false;
                match result {
                    Ok((rows, review)) => {
                        this.history.rows = Some(rows);
                        if let Some(r) = review {
                            this.app_store.update(cx, |s, cx| {
                                s.library.uninstall_reviews.push_back(r);
                                cx.notify()
                            });
                        }
                    }
                    Err(e) => this.history.error = Some(e.to_string()),
                }
                cx.notify()
            },
        )
        .detach();
    }

    pub(super) fn history_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = Locale::current(cx);
        let busy = self.history.busy;
        let mut panel = v_flex()
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("uninstall-history")
                            .label(t(l, "uninstall_review.history"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.history.rows.take().is_none() {
                                    this.history_action(None, cx)
                                }
                                this.history.confirm = None;
                                cx.notify()
                            })),
                    )
                    .when(self.history.rows.is_some(), |bar| {
                        bar.child(
                            Button::new("history-refresh")
                                .label(t(l, "uninstall_review.refresh"))
                                .disabled(busy)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.history_action(None, cx)),
                                ),
                        )
                    }),
            )
            .children(self.history.error.clone());
        if let Some(rows) = &self.history.rows {
            panel = panel.child(div().text_sm().child(t(l, "uninstall_review.help")));
            if rows.is_empty() {
                panel = panel.child(t(l, "uninstall_review.no_history"))
            }
            for (i, r) in rows.iter().enumerate() {
                let confirm = self.history.confirm.as_ref() == Some(&r.id);
                let row = r.clone();
                let mut buttons = h_flex().gap_2();
                panel = panel
                    .child(div().child(r.name.clone()))
                    .child(div().text_sm().child(r.target.clone()));
                if let Some(path) = &r.backup {
                    let dir = PathBuf::from(path).parent().map(|p| p.to_owned());
                    panel = panel
                        .child(div().text_sm().child(t(
                            l,
                            match r.status.as_str() {
                                "restored" => "uninstall_review.restored",
                                "removed" => "uninstall_review.removed",
                                _ => "uninstall_review.exported",
                            },
                        )))
                        .child(div().text_sm().child(path.clone()));
                    buttons = buttons.child(
                        Button::new(("open-backup", i))
                            .small()
                            .label(t(l, "uninstall_review.open"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let (Some(dir), Some(global)) =
                                    (&dir, YeziGlobal::try_global(cx))
                                {
                                    this.history.error = global
                                        .core
                                        .installer()
                                        .open_folder(dir)
                                        .err()
                                        .map(|e| e.to_string());
                                    cx.notify()
                                }
                            })),
                    );
                }
                if r.status != "restored" {
                    buttons = buttons.child(
                        Button::new(("history-action", i))
                            .small()
                            .disabled(busy)
                            .label(t(
                                l,
                                if r.backup.is_none() {
                                    "uninstall_review.rescan"
                                } else if confirm {
                                    "uninstall_review.confirm_restore"
                                } else {
                                    "uninstall_review.restore"
                                },
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if row.backup.is_some()
                                    && this.history.confirm.as_ref() != Some(&row.id)
                                {
                                    this.history.confirm = Some(row.id.clone());
                                    cx.notify()
                                } else {
                                    this.history_action(Some(row.clone()), cx)
                                }
                            })),
                    );
                }
                panel = panel.child(buttons);
            }
        }
        panel
    }
}
