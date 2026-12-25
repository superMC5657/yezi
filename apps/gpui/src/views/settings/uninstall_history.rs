use super::*;
use crate::assets::YeziIcon;
use crate::components::{copy_icon, ActionButton, CopyMark};
use crate::stores::library_store::{ReviewPlan, UninstallReview};
use crate::theme::FONT_WEIGHT_MEDIUM;
use gpui_component::Disableable;
use yezi_core::services::{HistoryAction, LifecycleAction, UninstallHistory};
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
    /// 刚复制过备份路径的那条记录。
    copied: CopyMark<String>,
}

/// App name with its version, or `old → new` for an update that changed it.
fn heading(row: &UninstallHistory) -> String {
    let version = [row.previous_version.as_deref(), row.version.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" → ");
    format!("{} {version}", row.name)
}

/// What ran and how it ended.
fn outcome(l: Locale, row: &UninstallHistory) -> String {
    let status = t(
        l,
        match row.status.as_str() {
            "pending" => "uninstall_review.pending",
            "restart_required" => "uninstall_review.restart_required",
            "install_needs_verification" => "uninstall_review.install_needs_verification",
            "needs_review" => "uninstall_review.uncertain",
            "deleted" => "uninstall_review.deleted",
            "restored" => "uninstall_review.restored",
            "corrupt" => "uninstall_review.corrupt",
            "exported" => "uninstall_review.exported",
            "removed" if row.backup.is_some() => "uninstall_review.removed",
            "completed" | "removed" => "uninstall_review.completed",
            "scan" => "uninstall_review.scan",
            "quarantined" => "uninstall_review.quarantined",
            "quarantine_pending" => "uninstall_review.uncertain",
            "cancelled" => "uninstall_review.cancelled",
            "failed" => "uninstall_review.action_failed",
            _ => "uninstall_review.uncertain",
        },
    );
    let Some(action) = row.action else {
        return status.to_owned();
    };
    let action = t(
        l,
        match action {
            HistoryAction::Install => "uninstall_review.action_install",
            HistoryAction::Update => "uninstall_review.action_update",
            HistoryAction::Uninstall => "uninstall_review.action_uninstall",
            HistoryAction::Cleanup => "uninstall_review.action_cleanup",
        },
    );
    format!("{action} · {status}")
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
                        this.history_action(None, this.history.offset, cx);
                    }
                    Err(e) => this.history.error = Some(e.to_string()),
                }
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
        let mut panel = SettingsRow::new(t(l, "uninstall_review.history"))
            .hint(t(l, "uninstall_review.help"))
            .when(open, |row| {
                row.icon_button(
                    ActionButton::icon_only(
                        "history-refresh",
                        YeziIcon::RefreshCw,
                        t(l, "uninstall_review.refresh"),
                    )
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.history_action(None, offset, cx)),
                    ),
                )
            })
            .icon_button(
                ActionButton::disclosure("history-trigger", open, l)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.history.rows.take().is_none() {
                            this.history_action(None, 0, cx);
                        }
                        cx.notify()
                    })),
            )
            .when_some(self.history.error.clone(), |row, e| {
                row.status(InlineNotice::new(NoticeTone::Error, e))
            })
            .when_some(
                self.backup_notice.read(cx).feedback().cloned(),
                |row, entry| row.status(InlineNotice::new(entry.tone, entry.text)),
            )
            .when_some(self.history.refresh_error.clone(), |row, e| {
                row.status(InlineNotice::new(NoticeTone::Warning, e))
            });
        if let Some(rows) = &self.history.rows {
            let meta = || {
                div()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
            };
            if rows.is_empty() {
                panel = panel.details(settings_note(t(l, "uninstall_review.no_history"), theme));
            }
            let mut list = v_flex().w_full().gap(px(6.0));
            for (i, r) in rows.iter().enumerate() {
                let size = r.size_bytes.map(crate::utils::app_helper::format_bytes);
                let mono = || meta().font_family(theme.mono_font_family.clone());
                let mut card = v_flex()
                    .w_full()
                    .gap(px(2.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(theme.radii.sm)
                    .bg(palette.bg_fill_control)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child(heading(r)),
                            )
                            .child(meta().child(format!(
                                "{} · {}",
                                outcome(l, r),
                                crate::utils::time::format_local_datetime(r.created)
                            ))),
                    )
                    .children((!r.target.is_empty()).then(|| mono().child(r.target.clone())))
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
                    let id = r.id.clone();
                    let copied = self.history.copied.is(&r.id);
                    buttons = buttons.child(
                        Button::new(("copy-backup", i))
                            .small()
                            .icon(copy_icon(copied, YeziIcon::Copy, px(13.0), cx))
                            .label(t(l, "uninstall_review.copy"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                CopyMark::copy(
                                    this,
                                    |this| &mut this.history.copied,
                                    id.clone(),
                                    path.clone(),
                                    cx,
                                );
                            })),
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
            if !rows.is_empty() {
                panel = panel.details(list);
            }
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
            let clear_backups = self.history.has_kept_backups.then(|| {
                ActionButton::new(
                    "history-clear-backups",
                    t(l, "uninstall_review.clear_backups"),
                )
                .disabled(busy)
                .on_click(cx.listener(|this, _, _, cx| this.clear_backups(cx)))
            });
            if clear_backups.is_some() || pages.iter().any(Option::is_some) {
                panel = panel.details(settings_actions().children(clear_backups).children(
                    pages.into_iter().flatten().map(|(id, label, page)| {
                        ActionButton::new(id, t(l, label)).disabled(busy).on_click(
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

    #[test]
    fn rows_name_the_run_its_result_and_the_replaced_version() {
        let row = |status: &str, action, previous: Option<&str>| UninstallHistory {
            id: "row".into(),
            app_id: "org/tool".into(),
            name: "Tool".into(),
            created: 1,
            target: "fixture".into(),
            backup: None,
            status: status.into(),
            digest: None,
            installation_id: None,
            version: Some("2.0".into()),
            previous_version: previous.map(Into::into),
            action,
            size_bytes: None,
            can_restore: false,
            can_delete: false,
            can_rescan: false,
        };
        for (status, action, previous, title, text) in [
            (
                "completed",
                Some(HistoryAction::Update),
                Some("1.0"),
                "Tool 1.0 → 2.0",
                "更新 · 已完成",
            ),
            (
                "completed",
                Some(HistoryAction::Install),
                None,
                "Tool 2.0",
                "安装 · 已完成",
            ),
            (
                "failed",
                Some(HistoryAction::Install),
                None,
                "Tool 2.0",
                "安装 · 失败",
            ),
            (
                "cancelled",
                Some(HistoryAction::Uninstall),
                None,
                "Tool 2.0",
                "卸载 · 已取消",
            ),
            ("needs_review", None, None, "Tool 2.0", "待核对"),
            ("deleted", None, None, "Tool 2.0", "备份已删除"),
        ] {
            let row = row(status, action, previous);
            assert_eq!(heading(&row), title);
            assert_eq!(outcome(Locale::ZhCn, &row), text);
        }
    }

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
                previous_version: None,
                action: Some(HistoryAction::Cleanup),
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
        let toggle_dirs = vcx.debug_bounds("settings-toggle-scan-dirs").unwrap();
        assert!(trigger.top() > add_dir.bottom());
        assert!(refresh.right() <= trigger.left());
        assert!((trigger.right() - toggle_dirs.right()).abs() < px(1.0));
        assert!((refresh.right() - add_dir.right()).abs() < px(1.0));
        // A single short page has nowhere to go, so no pager is drawn.
        // Registry exports alone do not surface the kept-backups cleanup button.
        assert!(vcx.debug_bounds("history-clear-backups").is_none());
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
