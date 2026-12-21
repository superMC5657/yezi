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
    refresh_error: Option<String>,
    revision: u64,
    has_kept_backups: bool,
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
        self.history.refresh_error = None;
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
                let kept = api.has_kept_backups().await.unwrap_or(false);
                Ok::<_, yezi_core::AppError>((
                    api.uninstall_history_page(offset, PAGE + 1),
                    review,
                    kept,
                ))
            },
            move |this, result, cx| {
                this.history.busy = false;
                match result {
                    Ok((rows, review, kept)) => {
                        this.history.has_kept_backups = kept;
                        this.finish_history(offset, epoch, rows, review, cx);
                    }
                    Err(e) => this.history.error = Some(e.to_string()),
                }
                this.refresh_history(this.app_store.read(cx).library.history_revision, cx);
                cx.notify()
            },
        )
        .detach();
    }

    /// Deletes retained `quarantine/` stores and parked `.yezi-` upgrade backups.
    fn clear_backups(&mut self, cx: &mut Context<Self>) {
        if self.history.busy {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.history.error = None;
        self.backup_notice.update(cx, |n, cx| n.clear(cx));
        self.history.busy = true;
        cx.notify();
        spawn_core(
            cx,
            async move { core.installer().clear_kept_backups().await },
            |this, result, cx| {
                this.history.busy = false;
                match result {
                    Ok(report) => {
                        let l = Locale::current(cx);
                        let (removed, failed) =
                            (report.removed.to_string(), report.failed.to_string());
                        if report.failed > 0 {
                            let text = t_args(
                                l,
                                "uninstall_review.clear_backups_partial",
                                &[("removed", &removed), ("failed", &failed)],
                            );
                            this.backup_notice
                                .update(cx, |n, cx| n.show_warning(text, cx));
                        } else {
                            let text = t_args(
                                l,
                                "uninstall_review.clear_backups_done",
                                &[("removed", &removed), ("failed", &failed)],
                            );
                            this.backup_notice
                                .update(cx, |n, cx| n.show_success(text, cx));
                        }
                    }
                    Err(e) => this.history.error = Some(e.to_string()),
                }
                this.history_action(None, this.history.offset, cx);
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
                self.history.refresh_error = Some(format!(
                    "{}: {e}",
                    t(Locale::current(cx), "uninstall_review.refresh_failed")
                ))
            }
        }
    }

    pub(super) fn history_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = Locale::current(cx);
        let theme = &YeziTheme::global(cx).clone();
        let palette = &theme.palette;
        let busy = self.history.busy;
        let offset = self.history.offset;
        let open = self.history.rows.is_some();
        let mut actions = h_flex().items_center().gap(px(8.0));
        if open
            && (self.history.has_kept_backups
                || self
                    .history
                    .rows
                    .as_ref()
                    .is_some_and(|rows| rows.iter().any(|r| r.backup.is_some())))
        {
            actions = actions.child(settings_fill_button(
                "history-clear-backups",
                None,
                t(l, "uninstall_review.clear_backups"),
                busy,
                theme,
                cx.listener(|this, _, _, cx| this.clear_backups(cx)),
            ));
        }
        if open {
            actions = actions.child(settings_fill_button(
                "history-refresh",
                Some(YeziIcon::RefreshCw),
                t(l, "uninstall_review.refresh"),
                busy,
                theme,
                cx.listener(move |this, _, _, cx| this.history_action(None, offset, cx)),
            ));
        }
        actions = actions.child(settings_fill_button(
            "history-trigger",
            Some(if open {
                YeziIcon::ChevronUp
            } else {
                YeziIcon::ChevronDown
            }),
            t(
                l,
                if open {
                    "common.collapse"
                } else {
                    "common.expand"
                },
            ),
            busy,
            theme,
            cx.listener(|this, _, _, cx| {
                if this.history.rows.take().is_none() {
                    this.history_action(None, 0, cx);
                }
                cx.notify()
            }),
        ));
        let mut panel = settings_col_row(true, 8.0, theme)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(settings_row_label(t(l, "uninstall_review.history"), theme))
                    .child(actions),
            )
            .when_some(self.history.error.clone(), |this, e| {
                this.child(InlineNotice::new(NoticeTone::Error, e))
            })
            .when_some(
                self.backup_notice.read(cx).feedback().cloned(),
                |this, entry| this.child(InlineNotice::new(entry.tone, entry.text)),
            )
            .when_some(self.history.refresh_error.clone(), |this, e| {
                this.child(InlineNotice::new(NoticeTone::Warning, e))
            });
        if let Some(rows) = &self.history.rows {
            let meta = || {
                div()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
            };
            panel = panel.child(meta().child(t(l, "uninstall_review.help")));
            if rows.is_empty() {
                panel = panel.child(meta().child(t(l, "uninstall_review.no_history")));
            }
            let mut list = v_flex().w_full().gap(px(6.0));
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
                let size = r.size_bytes.map(crate::utils::app_helper::format_bytes);
                let mono = || meta().font_family(theme.mono_font_family.clone());
                let mut card = v_flex()
                    .w_full()
                    .gap(px(2.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(theme.radii.sm)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_panel)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(settings_row_label(
                                format!("{} {}", r.name, r.version.as_deref().unwrap_or_default()),
                                theme,
                            ))
                            .child(meta().child(format!(
                                "{} · {}",
                                t(l, status),
                                crate::utils::time::format_local_datetime(r.created)
                            ))),
                    )
                    .child(mono().child(r.target.clone()))
                    .children(r.backup.as_ref().map(|backup| {
                        mono().child(match &size {
                            Some(size) => format!("{backup} · {size}"),
                            None => backup.clone(),
                        })
                    }));
                if r.status == "corrupt"
                    || r.installation_id.as_deref().unwrap_or_default().is_empty()
                {
                    list = list.child(card);
                    continue;
                }
                let mut buttons = h_flex().gap_2().pt(px(4.0)).flex_wrap();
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
                card = card.child(buttons);
                list = list.child(card);
            }
            panel = panel.child(list);
            // Like Tauri, only the page buttons that lead somewhere are shown.
            let pages = [
                (offset > 0).then(|| {
                    (
                        "history-prev",
                        "uninstall_review.prev",
                        offset.saturating_sub(PAGE),
                    )
                }),
                self.history.has_next.then(|| {
                    (
                        "history-next",
                        "uninstall_review.next",
                        offset.saturating_add(PAGE),
                    )
                }),
            ];
            if pages.iter().any(Option::is_some) {
                panel = panel.child(h_flex().w_full().justify_end().gap(px(8.0)).children(
                    pages.into_iter().flatten().map(|(id, label, page)| {
                        settings_fill_button(
                            id,
                            None,
                            t(l, label),
                            busy,
                            theme,
                            cx.listener(move |this, _, _, cx| this.history_action(None, page, cx)),
                        )
                    }),
                ));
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
        // The history row sits below the scan directories and keeps its controls on the right.
        let trigger = vcx.debug_bounds("history-trigger").unwrap();
        let refresh = vcx.debug_bounds("history-refresh").unwrap();
        let add_dir = vcx.debug_bounds("settings-add-scan-dir").unwrap();
        assert!(trigger.top() > add_dir.bottom());
        assert!(refresh.right() <= trigger.left());
        assert!((trigger.right() - add_dir.right()).abs() < px(1.0));
        // A single short page has nowhere to go, so no pager is drawn.
        assert!(vcx.debug_bounds("history-prev").is_none());
        assert!(vcx.debug_bounds("history-next").is_none());
        assert!(vcx.debug_bounds("history-delete-backup-0").is_some());
        assert!(vcx.debug_bounds("history-rescan-0").is_some());
        assert!(vcx.debug_bounds("history-rescan-2").is_none());
        assert!(vcx.debug_bounds("history-restore-0").is_none());
        assert!(vcx.debug_bounds("history-restore-1").is_some());
        assert!(vcx.debug_bounds("history-delete-backup-1").is_none());
        assert!(vcx.debug_bounds("history-restore-2").is_none());
        assert!(vcx.debug_bounds("history-delete-backup-2").is_none());
        section.read_with(&vcx, |s, _| {
            assert!(s.history.error.is_none());
            assert!(s
                .history
                .refresh_error
                .as_ref()
                .unwrap()
                .contains("refresh error"))
        });
        store.read_with(&vcx, |s, _| {
            assert_eq!(s.library.uninstall_reviews[0].token(), "ticket")
        });

        // Only the extra record proves that a full page has a successor.
        for (count, has_next) in [(PAGE + 1, true), (PAGE, false)] {
            section.update(&mut vcx, |section, cx| {
                let mut rows = section.history.rows.clone().unwrap();
                rows.resize(count as usize, rows[0].clone());
                section.finish_history(PAGE, 0, Ok(rows), None, cx);
                assert_eq!(section.history.offset, PAGE);
                assert_eq!(section.history.has_next, has_next);
                assert_eq!(section.history.rows.as_ref().unwrap().len(), PAGE as usize);
                cx.notify()
            });
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            assert!(vcx.debug_bounds("history-prev").is_some());
            assert_eq!(vcx.debug_bounds("history-next").is_some(), has_next);
        }
    }
}
