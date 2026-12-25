//! `AppImportModal` 的渲染层（1:1 对齐 Tauri `AppImportModal.tsx`）。

use super::*;
use crate::components::app_card::CardFocus as _;
use crate::components::status_icon;
use crate::components::RevealOnFocus as _;

impl Render for AppImportModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon_store = self.app_store.read(cx).icon_store();
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let add_disabled = self.is_loading || self.is_saving_paths || self.is_importing;
        let scope_bar = v_flex()
            .w_full()
            .flex_shrink_0()
            .px(px(20.0))
            .py(px(8.0))
            .gap(px(8.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .id("import-scope-toggle")
                            .text_focus(
                                palette.focus_ring,
                                t(locale, "import_modal.scan_scope_title"),
                            )
                            .aria_expanded(self.is_scope_expanded)
                            .rounded(theme.radii.xs)
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .text_color(palette.text_secondary)
                            .hover(|s| s.text_color(palette.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.is_scope_expanded = !this.is_scope_expanded;
                                cx.notify();
                            }))
                            .child(
                                Icon::new(if self.is_scope_expanded {
                                    YeziIcon::ChevronDown
                                } else {
                                    YeziIcon::ChevronRight
                                })
                                .size(px(13.0)),
                            )
                            .child(t(locale, "import_modal.scan_scope_title"))
                            .child(CountBadge::new(self.custom_dirs.len()).hide_zero(true)),
                    )
                    .child(
                        h_flex()
                            .id("import-add-custom-dir")
                            .card_focus(palette.focus_ring, t(locale, "custom_scan_dirs.add"))
                            .tab_stop(!add_disabled)
                            .h(px(28.0))
                            .px(px(10.0))
                            .gap(px(5.0))
                            .items_center()
                            .rounded(theme.radii.sm)
                            .bg(palette.bg_fill_control)
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .text_color(palette.text_primary)
                            .when(add_disabled, |d| d.opacity(0.45).cursor_default())
                            .when(!add_disabled, |d| {
                                d.cursor_pointer()
                                    .hover(|h| h.bg(palette.bg_fill_control_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pick_add_custom_dir(cx);
                                    }))
                            })
                            .child(Icon::new(YeziIcon::FolderPlus).size(px(12.0)))
                            .child(t(locale, "custom_scan_dirs.add")),
                    ),
            )
            .when(
                self.is_scope_expanded || self.path_error.is_some(),
                |this| {
                    this.child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .child(t(locale, "import_modal.scan_scope_builtin")),
                            )
                            .when_some(self.path_error.clone(), |col, err| {
                                col.child(
                                    InlineNotice::new(NoticeTone::Error, err)
                                        .size(InlineNoticeSize::Xs),
                                )
                            })
                            .when(!self.custom_dirs.is_empty(), |col| {
                                let chips: Vec<AnyElement> = self
                                    .custom_dirs
                                    .iter()
                                    .enumerate()
                                    .map(|(ix, entry)| {
                                        let path = entry.path.clone();
                                        h_flex()
                                            .id(("import-custom-dir-chip", ix))
                                            .items_center()
                                            .gap(px(6.0))
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(theme.radii.xs)
                                            .bg(palette.bg_fill_control)
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_secondary)
                                            .child(
                                                div()
                                                    .font_family(theme.mono_font_family.clone())
                                                    .child(path.clone()),
                                            )
                                            .when(!entry.exists, |chip| {
                                                chip.child(
                                                    div().text_color(palette.text_tertiary).child(
                                                        format!(
                                                            "· {}",
                                                            t(locale, "custom_scan_dirs.missing")
                                                        ),
                                                    ),
                                                )
                                            })
                                            .child(
                                                Button::new(("import-rm-dir", ix))
                                                    .ghost()
                                                    .xsmall()
                                                    .compact()
                                                    .icon(
                                                        Icon::new(YeziIcon::Trash2).size(px(11.0)),
                                                    )
                                                    .disabled(
                                                        self.is_saving_paths || self.is_loading,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.remove_custom_dir(&path, cx);
                                                        },
                                                    )),
                                            )
                                            .into_any_element()
                                    })
                                    .collect();
                                col.child(
                                    h_flex().w_full().flex_wrap().gap(px(6.0)).children(chips),
                                )
                            }),
                    )
                },
            );

        let show_toolbar = !self.is_loading && self.error.is_none() && !self.matches.is_empty();
        let all_selected =
            self.eligible_count() > 0 && self.selected_ids.len() == self.eligible_count();

        let total_s = self.matches.len().to_string();
        let selected_s = self.selected_ids.len().to_string();
        let summary_text = t_args(
            locale,
            "import_modal.summary",
            &[
                ("total", total_s.as_str()),
                ("selected", selected_s.as_str()),
            ],
        );

        let batch_toolbar = if show_toolbar {
            Some(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(20.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        h_flex()
                            .id("import-select-all-toggle")
                            .text_focus(palette.focus_ring, t(locale, "import_modal.select_all"))
                            .role(gpui::Role::CheckBox)
                            .aria_toggled(all_selected.into())
                            .rounded(theme.radii.xs)
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_select_all(cx);
                            }))
                            .child(render_checkbox(all_selected, theme))
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "import_modal.select_all")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.base)
                            .text_color(palette.text_secondary)
                            .child(summary_text),
                    ),
            )
        } else {
            None
        };

        let weak_entity = cx.weak_entity();
        let list_body = if self.is_loading {
            v_flex()
                .w_full()
                .py(px(60.0))
                .px(px(20.0))
                .items_center()
                .justify_center()
                .gap(px(16.0))
                .child(status_icon(
                    YeziIcon::LoaderCircle,
                    px(32.0),
                    Some(palette.text_tertiary),
                ))
                .child(
                    v_flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(theme.typography.md)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(t(locale, "import_modal.scanning")),
                        )
                        .child(
                            div()
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_tertiary)
                                .child(t(locale, "import_modal.comparing")),
                        ),
                )
                .into_any_element()
        } else if let Some(err) = self.error.clone() {
            StatusBanner::new(NoticeTone::Error, err).into_any_element()
        } else if self.matches.is_empty() && self.unavailable.is_empty() {
            EmptyState::new()
                .icon(YeziIcon::CheckCircle2)
                .icon_size(px(40.0))
                .success_icon(true)
                .title(t(locale, "import_modal.empty_title"))
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = self
                .matches
                .iter()
                .enumerate()
                .map(|(row_ix, item)| {
                    let catalog_id = item.catalog_id.clone();
                    let is_selected = self.selected_ids.contains(&catalog_id);
                    let selected_src = self.selected_source_by_id.get(&catalog_id).copied();
                    let (candidates, selected_idx, active) =
                        active_candidate_of(item, selected_src);

                    let rate_s = format!("{}", (active.confidence * 100.0).round() as i64);
                    let rate_label = t_args(
                        locale,
                        "import_modal.match_rate",
                        &[("rate", rate_s.as_str())],
                    );
                    let tier_tag = match active.confidence_tier {
                        ConfidenceTier::High => StatusTag::new(rate_label)
                            .tone(NoticeTone::Success)
                            .icon(YeziIcon::ShieldCheck),
                        ConfidenceTier::Medium => {
                            StatusTag::new(rate_label).icon(YeziIcon::ShieldHalf)
                        }
                        ConfidenceTier::Low => StatusTag::new(rate_label)
                            .tone(NoticeTone::Warning)
                            .icon(YeziIcon::AlertTriangle),
                    };

                    let detected_name = detected_name_of(&active, &item.name).map(str::to_string);
                    let publisher = active
                        .scanned
                        .publisher
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let pkg_name = active.scanned.package_name.clone();
                    let reasons: Vec<MatchReason> = active
                        .match_reasons
                        .iter()
                        .copied()
                        .take(MAX_REASON_TAGS)
                        .collect();

                    let version_label = if active.local_version.trim().is_empty() {
                        t(locale, "import_modal.local_version_unknown").to_string()
                    } else {
                        let stripped = strip_version_prefix(&active.local_version);
                        t_args(
                            locale,
                            "import_modal.local_version",
                            &[("version", stripped)],
                        )
                    };
                    let repo_label = t_args(
                        locale,
                        "import_modal.catalog_repo",
                        &[("repo", item.catalog_id.as_str())],
                    );

                    let path_row = active
                        .resolved_executable_path
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(|p| {
                            (
                                YeziIcon::Terminal,
                                t_args(locale, "import_modal.executable", &[("path", p)]),
                            )
                        })
                        .or_else(|| {
                            active
                                .scanned
                                .install_location
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .map(|p| {
                                    (
                                        YeziIcon::Folder,
                                        t_args(locale, "import_modal.location", &[("path", p)]),
                                    )
                                })
                        });

                    let toggle_id = catalog_id.clone();

                    let explicit_choice = requires_desktop_choice(item);
                    let awaiting_source = !can_select_source(
                        item,
                        self.selected_source_by_id.get(&item.catalog_id).copied(),
                    );
                    let source_widget: Option<AnyElement> = if candidates.len() > 1
                        || explicit_choice
                    {
                        let active_label = if awaiting_source {
                            t(locale, "import_modal.source_switch_label").to_owned()
                        } else {
                            let sk = active.scanned.source_kind.unwrap_or(SourceKind::Registry);
                            let base = t(locale, source_kind_i18n_key(sk));
                            if let Some(pkg) = active.scanned.package_name.as_deref() {
                                format!("{base} · {pkg}")
                            } else {
                                base.to_string()
                            }
                        };
                        let menu_items: Vec<FlyoutMenuItem> = candidates
                            .iter()
                            .enumerate()
                            .filter(|(_, cand)| {
                                !explicit_choice || desktop_binding_of(cand).is_some()
                            })
                            .map(|(c_ix, cand)| {
                                let sk = cand.scanned.source_kind.unwrap_or(SourceKind::Registry);
                                let base = t(locale, source_kind_i18n_key(sk));
                                let label = if let Some(pkg) = cand.scanned.package_name.as_deref()
                                {
                                    format!("{base} · {pkg}")
                                } else {
                                    base.to_string()
                                };
                                let label = if cand.deb_entry_choice.is_some() {
                                    format!("{label} · {}", cand.scanned.display_name)
                                } else {
                                    label
                                };
                                let label = if desktop_binding_of(cand).is_some() {
                                    format!(
                                        "{label} · {}",
                                        cand.resolved_executable_path
                                            .as_deref()
                                            .unwrap_or_default()
                                    )
                                } else {
                                    label
                                };
                                let cid = item.catalog_id.clone();
                                let weak = weak_entity.clone();
                                FlyoutMenuItem::action(label, move |_, _, cx| {
                                    let _ = weak.update(cx, |m, cx| {
                                        m.select_source(&cid, c_ix, cx);
                                    });
                                })
                                .checked(c_ix == selected_idx && !awaiting_source)
                            })
                            .collect();
                        let trigger = Button::new(("import-src-select", row_ix))
                            .secondary()
                            .xsmall()
                            .h(px(22.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(theme.typography.xs)
                                    .child(active_label)
                                    .child(Icon::new(YeziIcon::ChevronDown).size(px(11.0))),
                            );
                        Some(
                            div()
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(FlyoutMenu::new(trigger).items(menu_items))
                                .into_any_element(),
                        )
                    } else {
                        active.scanned.source_kind.map(|sk| {
                            StatusTag::new(t(locale, source_kind_i18n_key(sk))).into_any_element()
                        })
                    };
                    let self_managed = active
                        .scanned
                        .link_target
                        .is_some()
                        .then(|| StatusTag::new(t(locale, "installed.self_managed")));

                    h_flex()
                        .id(("import-match-row", row_ix))
                        .debug_selector(move || format!("import-row-{row_ix}"))
                        .card_focus(palette.focus_ring, item.name.clone())
                        .role(gpui::Role::CheckBox)
                        .aria_toggled(is_selected.into())
                        .w_full()
                        .px(px(16.0))
                        .py(px(12.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(if is_selected {
                            palette.brand_primary.alpha(0.45)
                        } else {
                            palette.border_subtle
                        })
                        .bg(if is_selected {
                            palette.brand_subtle
                        } else {
                            palette.bg_card
                        })
                        .cursor_pointer()
                        .hover(|s| {
                            if is_selected {
                                s
                            } else {
                                s.bg(palette.bg_hover)
                            }
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_select(&toggle_id, cx);
                        }))
                        .child(render_checkbox(is_selected, theme))
                        .child({
                            let frame = AppIconFrame::new(item.name.clone())
                                .app_id(item.catalog_id.clone())
                                .icon_bg(item.icon_bg.clone())
                                .remote_url_hint(item.icon.clone())
                                .size(AppIconFrameSize::Md);
                            match icon_store.clone() {
                                Some(store) => frame.icon_store(store),
                                None => frame,
                            }
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(4.0))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.md)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child(item.name.clone()),
                                        )
                                        .child(tier_tag)
                                        .when_some(source_widget, |row, sw| row.child(sw))
                                        .children(self_managed)
                                        .when(
                                            active.confidence_tier == ConfidenceTier::Low,
                                            |row| {
                                                row.child(
                                                    div()
                                                        .text_size(theme.typography.xs)
                                                        .text_color(palette.status_warning)
                                                        .child(t(
                                                            locale,
                                                            "import_modal.low_confidence_hint",
                                                        )),
                                                )
                                            },
                                        ),
                                )
                                .when(
                                    detected_name.is_some()
                                        || pkg_name.is_some()
                                        || publisher.is_some()
                                        || !reasons.is_empty(),
                                    |col| {
                                        col.child(
                                            h_flex()
                                                .w_full()
                                                .flex_wrap()
                                                .items_center()
                                                .gap(px(8.0))
                                                .text_size(theme.typography.sm)
                                                .text_color(palette.text_secondary)
                                                .when_some(detected_name, |r, dn| {
                                                    r.child(t_args(
                                                        locale,
                                                        "import_modal.detected_name",
                                                        &[("name", dn.as_str())],
                                                    ))
                                                })
                                                .when_some(pkg_name, |r, pkg| {
                                                    r.child(
                                                        div()
                                                            .font_family(
                                                                theme.mono_font_family.clone(),
                                                            )
                                                            .text_color(palette.text_tertiary)
                                                            .child(t_args(
                                                                locale,
                                                                "import_modal.package_name",
                                                                &[("pkg", pkg.as_str())],
                                                            )),
                                                    )
                                                })
                                                .when_some(publisher, |r, p| {
                                                    r.child(
                                                        div()
                                                            .text_color(palette.text_tertiary)
                                                            .child(t_args(
                                                                locale,
                                                                "import_modal.detected_publisher",
                                                                &[("publisher", p.as_str())],
                                                            )),
                                                    )
                                                })
                                                .children(reasons.into_iter().map(|reason| {
                                                    StatusTag::new(t(
                                                        locale,
                                                        match_reason_i18n_key(reason),
                                                    ))
                                                })),
                                        )
                                    },
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .text_size(theme.typography.sm)
                                        .text_color(palette.text_secondary)
                                        .child(version_label)
                                        .child(repo_label),
                                )
                                .when_some(path_row, |col, (icon, label)| {
                                    col.child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_tertiary)
                                            .font_family(theme.mono_font_family.clone())
                                            .child(Icon::new(icon).size(px(11.0)))
                                            .child(div().truncate().child(label)),
                                    )
                                }),
                        )
                        .reveal_on_focus()
                        .into_any_element()
                })
                .collect();

            v_flex()
                .w_full()
                .gap(px(8.0))
                .children(rows)
                .into_any_element()
        };

        // 固定范围条与全选工具条，仅列表区滚动
        let unavailable_rows = self
            .unavailable
            .iter()
            .cloned()
            .enumerate()
            .map(|(ix, link)| {
                let confirm = self.confirming_link.as_ref() == Some(&link.installation_id);
                h_flex()
                    .w_full()
                    .mb(px(8.0))
                    .gap(px(8.0))
                    .items_center()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.0))
                            .child(div().text_color(palette.text_primary).child(format!(
                                "{} · {}",
                                link.app_name,
                                t(locale, "import_modal.link_missing")
                            )))
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_secondary)
                                    .child(link.install_path.clone()),
                            )
                            .when(confirm, |col| {
                                col.child(
                                    div()
                                        .text_size(theme.typography.sm)
                                        .child(t(locale, "import_modal.forget_link")),
                                )
                            }),
                    )
                    .when(confirm, |row| {
                        row.child(
                            Button::new(("cancel-forget-link", ix))
                                .secondary()
                                .label(SharedString::from(t(locale, "import_modal.cancel")))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirming_link = None;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new(("forget-unavailable", ix))
                            .debug_selector(move || format!("forget-unavailable-{ix}"))
                            .secondary()
                            .label(SharedString::from(t(
                                locale,
                                if confirm {
                                    "installed.confirm_unmanage"
                                } else {
                                    "installed.unmanage"
                                },
                            )))
                            .disabled(add_disabled)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.forget_link(&link, cx)),
                            ),
                    )
            })
            .collect::<Vec<_>>();
        let body = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(scope_bar)
            .when_some(batch_toolbar, |col, bar| col.child(bar))
            .child(
                div()
                    .id("import-list-area-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .px(px(20.0))
                    .py(px(16.0))
                    .children(unavailable_rows)
                    .child(list_body),
            )
            .into_any_element();

        let footer = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(
                        Icon::new(YeziIcon::Info)
                            .size(px(13.0))
                            .text_color(palette.text_tertiary),
                    )
                    .child(div().truncate().child(t(locale, "import_modal.hint"))),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("import-cancel-btn")
                            .secondary()
                            .h(px(30.0))
                            .label(SharedString::from(t(locale, "import_modal.cancel")))
                            .disabled(self.is_importing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    )
                    .child(
                        Button::new("import-confirm-btn")
                            .debug_selector(|| "import-confirm".into())
                            .primary()
                            .h(px(30.0))
                            .label(SharedString::from(if self.is_importing {
                                t(locale, "import_modal.importing")
                            } else {
                                t(locale, "import_modal.import_btn")
                            }))
                            .disabled(
                                self.selected_ids.is_empty()
                                    || self.is_importing
                                    || self.is_loading,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start_import(cx);
                            })),
                    ),
            )
            .into_any_element();

        ModalShell::new("yezi-app-import-modal")
            .focus_handle(self.focus_handle.clone())
            .size(ModalSize::Lg)
            .flush()
            .scrollable_body(false)
            .title(t(locale, "import_modal.title"))
            .subtitle(t(locale, "import_modal.description"))
            .close_disabled(self.is_importing)
            .on_close(cx.listener(|this, _, _, cx| {
                if !this.is_importing {
                    this.close(cx);
                }
            }))
            .body(body)
            .footer(footer)
    }
}

pub(super) fn render_checkbox(checked: bool, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    h_flex()
        .w(px(15.0))
        .h(px(15.0))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(theme.radii.xs)
        .border_1()
        .border_color(if checked {
            palette.brand_primary
        } else {
            palette.border_default
        })
        .bg(if checked {
            palette.brand_primary
        } else {
            palette.bg_input
        })
        .when(checked, |b| {
            b.child(
                Icon::new(YeziIcon::Check)
                    .size(px(10.0))
                    .text_color(palette.btn_primary_text),
            )
        })
        .into_any_element()
}
