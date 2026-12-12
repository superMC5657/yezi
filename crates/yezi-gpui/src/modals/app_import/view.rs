//! `AppImportModal` 的渲染层。

use super::*;

impl Render for AppImportModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let icon_store = self.app_store.read(cx).icon_store();
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let header = h_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(18.0))
            .pb(px(14.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::ScanLine)
                                    .size(px(18.0))
                                    .text_color(palette.brand_primary),
                            )
                            .child(
                                div()
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.lg)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .child(t(locale, "import_modal.title")),
                            ),
                    )
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .text_size(theme.typography.sm)
                            .child(t(locale, "import_modal.description")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Button::new("import-rescan-btn")
                            .secondary()
                            .xsmall()
                            .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
                            .tooltip(SharedString::from(t(
                                locale,
                                if self.is_loading {
                                    "import_modal.scanning"
                                } else {
                                    "modal_copy.rescan"
                                },
                            )))
                            .disabled(self.is_loading || self.is_importing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.run_scan(cx);
                            })),
                    )
                    .child(
                        Button::new("import-close-btn")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                            .disabled(self.is_importing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    ),
            )
            .into_any_element();

        let scope_bar = v_flex()
            .w_full()
            .px(px(24.0))
            .py(px(8.0))
            .gap(px(8.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_canvas)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .id("import-scope-toggle")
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
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("import-open-settings-dirs")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(YeziIcon::Settings).size(px(12.0)))
                                    .label(SharedString::from(t(
                                        locale,
                                        "settings.custom_scan_dirs",
                                    )))
                                    .disabled(self.is_importing)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_custom_scan_settings(cx);
                                    })),
                            )
                            .child(
                                Button::new("import-add-custom-dir")
                                    .secondary()
                                    .xsmall()
                                    .icon(Icon::new(YeziIcon::FolderPlus).size(px(12.0)))
                                    .label(SharedString::from(t(locale, "custom_scan_dirs.add")))
                                    .disabled(
                                        self.is_loading
                                            || self.is_saving_paths
                                            || self.is_importing,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.pick_add_custom_dir(cx);
                                    })),
                            ),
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
                                            .border_1()
                                            .border_color(palette.border_subtle)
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
            !self.matches.is_empty() && self.selected_ids.len() == self.matches.len();
        let high_count = self
            .matches
            .iter()
            .filter(|m| is_high_confidence(m))
            .count();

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
                    .px(px(24.0))
                    .py(px(10.0))
                    .bg(palette.bg_canvas)
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                h_flex()
                                    .id("import-select-all-toggle")
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_select_all(cx);
                                    }))
                                    .child(render_checkbox(all_selected, theme))
                                    .child(
                                        div()
                                            .text_size(theme.typography.sm)
                                            .font_weight(FONT_WEIGHT_MEDIUM)
                                            .text_color(palette.text_primary)
                                            .child(t(locale, "import_modal.select_all")),
                                    ),
                            )
                            .when(high_count > 0 && high_count < self.matches.len(), |row| {
                                row.child(
                                    Button::new("import-select-high-btn")
                                        .ghost()
                                        .xsmall()
                                        .label(SharedString::from(t(
                                            locale,
                                            "import_modal.confidence_high",
                                        )))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.select_high_confidence_only(cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_secondary)
                            .child(summary_text),
                    ),
            )
        } else {
            None
        };

        let list_body = if self.is_loading {
            v_flex()
                .w_full()
                .py(px(36.0))
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(skeleton_box(px(40.0).into(), px(40.0).into(), cx))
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
                )
                .into_any_element()
        } else if let Some(err) = self.error.clone() {
            StatusBanner::new(NoticeTone::Error, err).into_any_element()
        } else if self.matches.is_empty() {
            EmptyState::new()
                .icon(YeziIcon::CheckCircle2)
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
                    let tier_tone = match active.confidence_tier {
                        ConfidenceTier::High => NoticeTone::Success,
                        ConfidenceTier::Medium => NoticeTone::Info,
                        ConfidenceTier::Low => NoticeTone::Warning,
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
                    let catalog_version_label =
                        (!item.catalog_version.trim().is_empty()).then(|| {
                            t_args(
                                locale,
                                "modal_copy.catalog_version",
                                &[("version", strip_version_prefix(&item.catalog_version))],
                            )
                        });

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

                    h_flex()
                        .id(("import-match-row", row_ix))
                        .w_full()
                        .p(px(14.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(if is_selected {
                            palette.brand_primary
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
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.md)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .child(item.name.clone()),
                                        )
                                        .child(StatusTag::new(rate_label).tone(tier_tone))
                                        .when_some(active.scanned.source_kind, |row, sk| {
                                            row.child(StatusTag::new(t(
                                                locale,
                                                source_kind_i18n_key(sk),
                                            )))
                                        })
                                        .when(candidates.len() > 1, |row| {
                                            let pills: Vec<AnyElement> = candidates
                                                .iter()
                                                .enumerate()
                                                .map(|(c_ix, cand)| {
                                                    let sk = cand
                                                        .scanned
                                                        .source_kind
                                                        .unwrap_or(SourceKind::Registry);
                                                    let base_label =
                                                        t(locale, source_kind_i18n_key(sk));
                                                    let label = if let Some(pkg) =
                                                        cand.scanned.package_name.as_deref()
                                                    {
                                                        format!("{base_label} · {pkg}")
                                                    } else {
                                                        base_label.to_string()
                                                    };
                                                    let cid = item.catalog_id.clone();
                                                    let active_cand = c_ix == selected_idx;
                                                    Button::new(("import-src", row_ix * 16 + c_ix))
                                                        .when(active_cand, |b| b.primary())
                                                        .when(!active_cand, |b| b.secondary())
                                                        .xsmall()
                                                        .compact()
                                                        .label(SharedString::from(label))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.select_source(&cid, c_ix, cx);
                                                            },
                                                        ))
                                                        .into_any_element()
                                                })
                                                .collect();
                                            row.child(
                                                h_flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .children(pills),
                                            )
                                        })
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
                                                .text_size(theme.typography.xs)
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
                                        .gap(px(8.0))
                                        .text_size(theme.typography.sm)
                                        .text_color(palette.text_secondary)
                                        .child(version_label)
                                        .when_some(catalog_version_label, |row, label| {
                                            row.child("·").child(label)
                                        })
                                        .child("·")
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
                        .into_any_element()
                })
                .collect();

            v_flex()
                .w_full()
                .gap(px(10.0))
                .children(rows)
                .into_any_element()
        };

        let body = v_flex()
            .w_full()
            .child(scope_bar)
            .when_some(batch_toolbar, |col, bar| col.child(bar))
            .child(div().w_full().p(px(20.0)).child(list_body))
            .into_any_element();

        let footer = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(14.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(
                        Icon::new(YeziIcon::Info)
                            .size(px(13.0))
                            .text_color(palette.brand_primary),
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
                            .label(SharedString::from(t(locale, "import_modal.cancel")))
                            .disabled(self.is_importing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    )
                    .child(
                        Button::new("import-confirm-btn")
                            .primary()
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
            .max_width(px(740.0))
            .max_height(Some(px(700.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}

pub(super) fn render_checkbox(checked: bool, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    h_flex()
        .w(px(16.0))
        .h(px(16.0))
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
                    .size(px(11.0))
                    .text_color(palette.btn_primary_text),
            )
        })
        .into_any_element()
}
