use super::*;
use crate::stores::library_store::{ReviewPlan, UninstallReview};
use gpui_component::Disableable;
use yezi_core::services::{LifecycleAction, UninstallHistory};
const PAGE: u32 = 25;

#[derive(Default)]
pub(super) struct Panel {
    rows: Option<Vec<UninstallHistory>>,
    offset: u32,
    has_next: bool,
    busy: bool,
    error: Option<String>,
    revision: u64,
}

impl StorageSection {
    pub(super) fn refresh_history(&mut self, revision: u64, cx: &mut Context<Self>) {
        if self.history.rows.is_some() && !self.history.busy && revision != self.history.revision {
            self.history_action(None, self.history.offset, cx);
        }
    }

    fn history_action(
        &mut self,
        row: Option<UninstallHistory>,
        offset: u32,
        cx: &mut Context<Self>,
    ) {
        if self.history.busy {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.history.error = None;
        self.history.busy = true;
        let library = &self.app_store.read(cx).library;
        self.history.revision = library.history_revision;
        let epoch = library.review_epoch;
        cx.notify();
        spawn_core(
            cx,
            async move {
                let api = core.installer();
                let review = if let Some(r) = row {
                    let outcome = api.rescan_leftovers(r.id).await?;
                    Some(UninstallReview::new(
                        r.app_id,
                        r.name,
                        ReviewPlan::Removal(outcome),
                    ))
                } else {
                    None
                };
                Ok::<_, yezi_core::AppError>((api.uninstall_history_page(offset, PAGE + 1), review))
            },
            move |this, result, cx| {
                this.history.busy = false;
                match result {
                    Ok((rows, review)) => this.finish_history(offset, epoch, rows, review, cx),
                    Err(e) => this.history.error = Some(e.to_string()),
                }
                this.refresh_history(this.app_store.read(cx).library.history_revision, cx);
                cx.notify()
            },
        )
        .detach();
    }

    fn finish_history(
        &mut self,
        offset: u32,
        epoch: u64,
        rows: yezi_core::AppResult<Vec<UninstallHistory>>,
        review: Option<UninstallReview>,
        cx: &mut Context<Self>,
    ) {
        if let Some(r) = review {
            self.app_store.update(cx, |s, cx| {
                if epoch == s.library.review_epoch {
                    s.library.uninstall_reviews.push_back(r);
                    cx.notify()
                } else if let Some(global) = YeziGlobal::try_global(cx) {
                    global.core.installer().revoke_review(r.token().into());
                }
            });
        }
        match rows {
            Ok(mut rows) => {
                self.history.has_next = rows.len() > PAGE as usize;
                rows.truncate(PAGE as usize);
                self.history.rows = Some(rows);
                self.history.offset = offset;
            }
            Err(e) => {
                self.history.error = Some(format!(
                    "{}: {e}",
                    t(Locale::current(cx), "uninstall_review.refresh_failed")
                ))
            }
        }
    }

    pub(super) fn history_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = Locale::current(cx);
        let busy = self.history.busy;
        let offset = self.history.offset;
        let mut bar = h_flex().gap_2().child(
            Button::new("uninstall-history")
                .debug_selector(|| "history-trigger".into())
                .label(t(l, "uninstall_review.history"))
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.history.rows.take().is_none() {
                        this.history_action(None, 0, cx);
                    }
                    cx.notify()
                })),
        );
        if self.history.rows.is_some() {
            for (id, label, page, disabled) in [
                ("history-refresh", "uninstall_review.refresh", offset, false),
                (
                    "history-prev",
                    "uninstall_review.prev",
                    offset.saturating_sub(PAGE),
                    offset == 0,
                ),
                (
                    "history-next",
                    "uninstall_review.next",
                    offset.saturating_add(PAGE),
                    !self.history.has_next,
                ),
            ] {
                bar = bar.child(
                    Button::new(id)
                        .debug_selector(move || id.into())
                        .label(t(l, label))
                        .disabled(busy || disabled)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.history_action(None, page, cx)),
                        ),
                );
            }
        }
        let mut panel = v_flex()
            .p_3()
            .gap_2()
            .child(bar)
            .children(self.history.error.clone());
        if let Some(rows) = &self.history.rows {
            panel = panel.child(div().text_sm().child(t(l, "uninstall_review.help")));
            if rows.is_empty() {
                panel = panel.child(t(l, "uninstall_review.no_history"));
            }
            for (i, r) in rows.iter().enumerate() {
                let status = match r.status.as_str() {
                    "pending" => "uninstall_review.pending",
                    "restart_required" => "uninstall_review.restart_required",
                    "install_needs_verification" => "uninstall_review.install_needs_verification",
                    "needs_review" => "uninstall_review.uncertain",
                    "restored" => "uninstall_review.restored",
                    "corrupt" => "uninstall_review.corrupt",
                    "exported" => "uninstall_review.exported",
                    "removed" if r.backup.is_some() => "uninstall_review.removed",
                    "completed" | "removed" => "uninstall_review.completed",
                    "scan" => "uninstall_review.scan",
                    "quarantined" => "uninstall_review.quarantined",
                    "quarantine_pending" => "uninstall_review.uncertain",
                    "cancelled" => "toast.uninstall_cancelled",
                    _ => "uninstall_review.uncertain",
                };
                let size = r
                    .size_bytes
                    .map(crate::utils::app_helper::format_bytes)
                    .unwrap_or_default();
                let mut buttons = h_flex().gap_2();
                panel = panel
                    .child(format!(
                        "{} {} · {}",
                        r.name,
                        r.version.as_deref().unwrap_or_default(),
                        crate::utils::time::format_local_datetime(r.created)
                    ))
                    .child(div().text_sm().child(r.target.clone()))
                    .child(div().text_sm().child(format!("{} {size}", t(l, status))))
                    .children(r.backup.clone());
                if r.status == "corrupt"
                    || r.installation_id.as_deref().unwrap_or_default().is_empty()
                {
                    continue;
                }
                if let Some(path) = &r.backup {
                    let path = path.clone();
                    buttons = buttons.child(
                        Button::new(("copy-backup", i))
                            .small()
                            .label(t(l, "uninstall_review.copy"))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.clone()))
                            }),
                    );
                    for (key, label, action) in [
                        (
                            "restore",
                            "uninstall_review.restore",
                            LifecycleAction::Restore,
                        ),
                        (
                            "delete-backup",
                            "uninstall_review.delete_backup",
                            LifecycleAction::DeleteBackup,
                        ),
                    ] {
                        if (action == LifecycleAction::Restore && !r.can_restore)
                            || (action == LifecycleAction::DeleteBackup && !r.can_delete)
                        {
                            continue;
                        }
                        let id = r.id.clone();
                        let title = t(l, label);
                        buttons = buttons.child(
                            Button::new((key, i))
                                .debug_selector(move || format!("history-{key}-{i}"))
                                .small()
                                .label(title)
                                .disabled(
                                    busy || self
                                        .app_store
                                        .read(cx)
                                        .library
                                        .pending_actions
                                        .contains(&id),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.app_store.update(cx, |s, cx| {
                                        s.preview_lifecycle(
                                            id.clone(),
                                            action,
                                            title.to_string(),
                                            cx,
                                        )
                                    })
                                })),
                        );
                    }
                }
                if r.can_rescan {
                    let row = r.clone();
                    buttons = buttons.child(
                        Button::new(("history-action", i))
                            .debug_selector(move || format!("history-rescan-{i}"))
                            .small()
                            .disabled(busy)
                            .label(t(l, "uninstall_review.rescan"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.history_action(Some(row.clone()), offset, cx)
                            })),
                    );
                }
                panel = panel.child(buttons);
            }
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{size, TestAppContext, VisualTestContext};
    use gpui_component::Root;
    use yezi_core::services::UninstallOutcome;

    #[gpui::test]
    fn uninstall_history_renders_only_permitted_actions_and_keeps_rescan(cx: &mut TestAppContext) {
        let mut view = None;
        let (store, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                let store = AppStore::init(cx);
                let st = store.clone();

                let section = cx.new(|cx| StorageSection::new(st, window, cx));
                view = Some(section.clone());

                (store, Root::new(section, window, cx))
            });
        let section = view.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1270.), px(900.)));
        section.update(&mut vcx, |section, cx| {
            let row = UninstallHistory {
                id: "backup".into(),
                app_id: "org/tool".into(),
                name: "Tool".into(),
                created: 1,
                target: "fixture".into(),
                backup: Some("fixture.reg".into()),
                status: "removed".into(),
                digest: None,
                installation_id: Some("instance".into()),
                version: Some("1".into()),
                size_bytes: Some(10),
                can_restore: false,
                can_delete: true,
                can_rescan: true,
            };
            // The same readback records exercise Tauri and GPUI. They are
            // established review actions, not a claim that Linux ran Mach-O.
            let mac_rows: Vec<UninstallHistory> = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/macos_portable_shell_history.json"
            )))
            .unwrap();
            // Use the exact completion callback fed by the production page query.
            let page_fixture = vec![row.clone(); (PAGE + 1) as usize];
            section.finish_history(0, 0, Ok(page_fixture), None, cx);
            assert!(section.history.has_next);
            assert_eq!(section.history.rows.as_ref().unwrap().len(), PAGE as usize);
            section.finish_history(PAGE, 0, Ok(vec![row.clone(); PAGE as usize]), None, cx);
            assert_eq!(section.history.offset, PAGE);
            assert!(
                !section.history.has_next,
                "a full final page is not evidence of another page"
            );

            let mut rows = vec![row];
            rows.extend(mac_rows);
            section.finish_history(0, 0, Ok(rows), None, cx);
            let preview = UninstallReview::new(
                "org/tool".into(),
                "Tool".into(),
                ReviewPlan::Removal(UninstallOutcome::Done {
                    token: "ticket".into(),
                    items: vec![],
                    read_only: vec![],
                    warning: None,
                    candidates: vec![],
                }),
            );
            section.finish_history(0, 0, Err("refresh error".into()), Some(preview), cx);
            cx.notify()
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        assert!(vcx.debug_bounds("history-trigger").is_some());
        assert!(vcx.debug_bounds("history-delete-backup-0").is_some());
        assert!(vcx.debug_bounds("history-rescan-0").is_some());
        assert!(vcx.debug_bounds("history-rescan-2").is_none());
        assert!(vcx.debug_bounds("history-restore-0").is_none());
        assert!(vcx.debug_bounds("history-restore-1").is_some());
        assert!(vcx.debug_bounds("history-delete-backup-1").is_none());
        assert!(vcx.debug_bounds("history-restore-2").is_none());
        assert!(vcx.debug_bounds("history-delete-backup-2").is_none());
        section.read_with(&vcx, |s, _| {
            assert!(s.history.error.as_ref().unwrap().contains("refresh error"))
        });
        store.read_with(&vcx, |s, _| {
            assert_eq!(s.library.uninstall_reviews[0].token(), "ticket")
        });
    }
}
