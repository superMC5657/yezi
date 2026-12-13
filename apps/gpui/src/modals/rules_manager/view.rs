//! `RulesManagerModal` 的渲染层。

use super::*;

impl Render for RulesManagerModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        self.app_store
            .read(cx)
            .track(crate::stores::Resource::Updates, window);
        let store_snap = self.app_store.read(cx);
        let update_rules = store_snap.library.update_rules.clone();
        let dismissed_watches = store_snap.library.dismissed_watches.clone();
        let installed_apps = store_snap.library.installed_apps.clone();
        let mut installed_by_id: HashMap<String, InstalledApp> = HashMap::new();
        for inst in &installed_apps {
            installed_by_id.insert(canonical_lookup_id(&inst.app_id), inst.clone());
        }
        let mut catalog_by_id: HashMap<String, AppSummary> = HashMap::new();
        // 合并目录（官方 + 本地库）作为身份来源，本地收录/自定义应用同样能解析名称与图标
        for sum in store_snap.full_merged_catalog_apps() {
            catalog_by_id.insert(canonical_lookup_id(&sum.core.id), sum.clone());
        }
        let icon_store = store_snap.icon_store();
        let mut updates_by_id: HashMap<String, UpdateItem> = HashMap::new();
        for upd in &store_snap.library.updates {
            updates_by_id.insert(canonical_lookup_id(&upd.app_id), upd.clone());
        }

        let FilteredRulesOutput {
            rules: filtered_rules,
            watches: filtered_watches,
            counts,
        } = filter_rules_and_watches(
            &update_rules,
            &dismissed_watches,
            self.rules_tab,
            &self.filter_query,
            &installed_by_id,
            &catalog_by_id,
        );
        let total_count = update_rules.len() + dismissed_watches.len();

        // 标题严格不挂角标（数量落在 Tab 上）
        let header = h_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(18.0))
            .pb(px(14.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(YeziIcon::Shield)
                            .size(px(18.0))
                            .text_color(palette.brand_primary),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(t(locale, "rules.title")),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("rules-toggle-add-btn")
                            .when(self.is_add_open, |b| {
                                b.secondary()
                                    .icon(Icon::new(YeziIcon::ChevronUp).size(px(13.0)))
                                    .label(SharedString::from(t(locale, "rules.collapse_add")))
                            })
                            .when(!self.is_add_open, |b| {
                                b.primary()
                                    .icon(Icon::new(YeziIcon::Plus).size(px(13.0)))
                                    .label(SharedString::from(t(locale, "rules.add_rule")))
                            })
                            .compact()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.is_add_open = !this.is_add_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("rules-close-btn")
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close(cx);
                            })),
                    ),
            )
            .into_any_element();

        let add_panel = if self.is_add_open {
            let inst_count_s = installed_apps.len().to_string();
            let installed_chips: Vec<AnyElement> = installed_apps
                .iter()
                .take(12)
                .enumerate()
                .map(|(ix, inst)| {
                    let active = self.selected_installed_id.as_deref().is_some_and(|s| {
                        canonical_lookup_id(s) == canonical_lookup_id(&inst.app_id)
                    });
                    let aid = inst.app_id.clone();
                    let label = if inst.version.trim().is_empty() {
                        inst.app_name.clone()
                    } else {
                        format!("{} v{}", inst.app_name, strip_version_prefix(&inst.version))
                    };
                    Button::new(("rules-pick-inst", ix))
                        .when(active, |b| b.primary())
                        .when(!active, |b| b.secondary())
                        .xsmall()
                        .compact()
                        .label(SharedString::from(label))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this
                                .selected_installed_id
                                .as_deref()
                                .is_some_and(|s| s == aid)
                            {
                                this.selected_installed_id = None;
                            } else {
                                this.selected_installed_id = Some(aid.clone());
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                })
                .collect();

            Some(
                v_flex()
                    .w_full()
                    .px(px(24.0))
                    .py(px(14.0))
                    .gap(px(10.0))
                    .bg(palette.card_bg_subtle)
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(
                                Icon::new(YeziIcon::Plus)
                                    .size(px(14.0))
                                    .text_color(palette.brand_primary),
                            )
                            .child(t(locale, "rules.form_manual_title")),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "rules.form_step_target")),
                            )
                            .when(!installed_chips.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_size(theme.typography.xs)
                                        .text_color(palette.text_tertiary)
                                        .child(t_args(
                                            locale,
                                            "rules.form_select_installed",
                                            &[("count", inst_count_s.as_str())],
                                        )),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .gap(px(6.0))
                                        .children(installed_chips),
                                )
                            })
                            .when(self.selected_installed_id.is_none(), |col| {
                                col.child(Input::new(&self.custom_id_input).small())
                            }),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "rules.form_step_action")),
                            )
                            .child(SegmentedControl::new(
                                "rules-manual-type",
                                self.rule_type,
                                vec![
                                    SegmentedOption::new(
                                        ManualRuleType::Frozen,
                                        t(locale, "rules.form_type_frozen"),
                                    )
                                    .icon(YeziIcon::Lock),
                                    SegmentedOption::new(
                                        ManualRuleType::Hidden,
                                        t(locale, "rules.form_type_hidden"),
                                    )
                                    .icon(YeziIcon::EyeOff),
                                    SegmentedOption::new(
                                        ManualRuleType::Skip,
                                        t(locale, "rules.form_type_skip"),
                                    )
                                    .icon(YeziIcon::SkipForward),
                                ],
                                cx.listener(|this, val: &ManualRuleType, _, cx| {
                                    this.rule_type = *val;
                                    cx.notify();
                                }),
                            ))
                            .when(self.rule_type == ManualRuleType::Skip, |col| {
                                col.child(
                                    div()
                                        .w(px(260.0))
                                        .child(Input::new(&self.skip_version_input).small()),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("rules-add-cancel")
                                    .secondary()
                                    .small()
                                    .label(SharedString::from(t(locale, "rules.cancel")))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.is_add_open = false;
                                        this.selected_installed_id = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("rules-add-submit")
                                    .primary()
                                    .small()
                                    .label(SharedString::from(if self.is_submitting {
                                        t(locale, "rules.form_saving")
                                    } else {
                                        t(locale, "rules.confirm_add")
                                    }))
                                    .disabled(self.is_submitting)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.submit_manual_rule(window, cx);
                                    })),
                            ),
                    ),
            )
        } else {
            None
        };

        let tabs_bar = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(10.0))
            .gap(px(8.0))
            .flex_wrap()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(palette.border_subtle)
            .child(
                SegmentedControl::new(
                    "rules-tab-filter",
                    self.rules_tab,
                    vec![
                        SegmentedOption::new(RulesTab::All, t(locale, "rules.tab_all_short"))
                            .count(counts.all),
                        SegmentedOption::new(
                            RulesTab::Skipped,
                            t(locale, "rules.tab_skipped_short"),
                        )
                        .icon(YeziIcon::SkipForward)
                        .count(counts.skipped),
                        SegmentedOption::new(RulesTab::Frozen, t(locale, "rules.tab_frozen_short"))
                            .icon(YeziIcon::Lock)
                            .count(counts.frozen),
                        SegmentedOption::new(RulesTab::Hidden, t(locale, "rules.tab_hidden_short"))
                            .icon(YeziIcon::EyeOff)
                            .count(counts.hidden),
                        SegmentedOption::new(RulesTab::Watch, t(locale, "rules.tab_watch_short"))
                            .icon(YeziIcon::Eye)
                            .count(counts.watch),
                    ],
                    cx.listener(|this, val: &RulesTab, _, cx| {
                        this.set_tab(*val, cx);
                    }),
                )
                .size(SegmentedSize::Compact),
            )
            .child(
                div()
                    .w(px(200.0))
                    .child(Input::new(&self.search_input).small()),
            );

        let list_body = if filtered_rules.is_empty() && filtered_watches.is_empty() {
            let mut empty = EmptyState::new().icon(YeziIcon::ShieldAlert).title(t(
                locale,
                if total_count == 0 {
                    "rules.empty_no_rules"
                } else {
                    "rules.empty_filtered"
                },
            ));
            if total_count == 0 && !self.is_add_open {
                empty = empty.action(
                    Button::new("rules-empty-add")
                        .primary()
                        .icon(Icon::new(YeziIcon::Plus).size(px(14.0)))
                        .label(SharedString::from(t(locale, "rules.add_first_rule")))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.is_add_open = true;
                            cx.notify();
                        })),
                );
            }
            empty.into_any_element()
        } else {
            let mut rows: Vec<AnyElement> = Vec::new();
            for (ix, (rule, identity)) in filtered_rules.into_iter().enumerate() {
                let app_id = rule.app_id.clone();
                let pending_update = updates_by_id.get(&canonical_lookup_id(&app_id)).cloned();
                let skip_badge = rule
                    .skipped_version
                    .as_deref()
                    .map(|v| t_args(locale, "rules.badge_skipped", &[("version", v)]));
                let date_str = format_rule_timestamp(rule.updated_at, locale);
                let effective_label =
                    t_args(locale, "rules.effective_at", &[("date", date_str.as_str())]);

                let id_skip = app_id.clone();
                let id_clear_skip = app_id.clone();
                let id_freeze = app_id.clone();
                let next_frozen = !rule.is_frozen;
                let id_hide = app_id.clone();
                let next_hidden = !rule.is_hidden;

                rows.push(
                    h_flex()
                        .id(("rules-row", ix))
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .child({
                            let frame = AppIconFrame::new(identity.display_name.clone())
                                .app_id(app_id.clone())
                                .icon_bg(identity.icon_bg.clone())
                                .remote_url_hint(identity.icon.clone())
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
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.md)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(identity.display_name),
                                        )
                                        .when(identity.show_id, |r| {
                                            r.child(
                                                div()
                                                    .font_family(theme.mono_font_family.clone())
                                                    .text_size(theme.typography.xs)
                                                    .text_color(palette.text_tertiary)
                                                    .truncate()
                                                    .child(app_id.clone()),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when_some(skip_badge, |r, lbl| {
                                            r.child(StatusTag::new(lbl).tone(NoticeTone::Warning))
                                        })
                                        .when(rule.is_frozen, |r| {
                                            r.child(
                                                StatusTag::new(t(locale, "rules.badge_frozen"))
                                                    .tone(NoticeTone::Info),
                                            )
                                        })
                                        .when(rule.is_hidden, |r| {
                                            r.child(StatusTag::new(t(locale, "rules.badge_hidden")))
                                        })
                                        .child(
                                            div()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(effective_label),
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .flex_shrink_0()
                                .when_some(pending_update, |btns, upd| {
                                    let latest_v = upd.latest_version.clone();
                                    let id_s = id_skip.clone();
                                    btns.child(
                                        Button::new(("rule-skip-btn", ix))
                                            .secondary()
                                            .xsmall()
                                            .label(SharedString::from(t(
                                                locale,
                                                "rules.skip_version",
                                            )))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_rule_skip_version(
                                                    &id_s,
                                                    Some(&latest_v),
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .when(rule.skipped_version.is_some(), |btns| {
                                    let id_s = id_clear_skip.clone();
                                    btns.child(
                                        Button::new(("rule-clear-skip-btn", ix))
                                            .secondary()
                                            .xsmall()
                                            .label(SharedString::from(t(
                                                locale,
                                                "rules.restore_reminder",
                                            )))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_rule_skip_version(&id_s, None, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new(("rule-freeze-btn", ix))
                                        .secondary()
                                        .xsmall()
                                        .label(SharedString::from(t(
                                            locale,
                                            if rule.is_frozen {
                                                "rules.unlock_version"
                                            } else {
                                                "rules.lock_version"
                                            },
                                        )))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_rule_frozen(&id_freeze, next_frozen, cx);
                                        })),
                                )
                                .child(
                                    Button::new(("rule-hide-btn", ix))
                                        .secondary()
                                        .xsmall()
                                        .label(SharedString::from(t(
                                            locale,
                                            if rule.is_hidden {
                                                "rules.unhide_app"
                                            } else {
                                                "rules.hide_app"
                                            },
                                        )))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_rule_hidden(&id_hide, next_hidden, cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                );
            }

            for (wix, (entry, identity)) in filtered_watches.into_iter().enumerate() {
                let app_id = entry.app_id.clone();
                let read_label = t_args(
                    locale,
                    "rules.badge_watch_read",
                    &[("version", entry.version.as_str())],
                );
                let date_str = format_rule_timestamp(entry.dismissed_at, locale);
                let dismissed_label =
                    t_args(locale, "rules.dismissed_at", &[("date", date_str.as_str())]);
                let id_restore = app_id.clone();

                rows.push(
                    h_flex()
                        .id(("rules-watch-row", wix))
                        .w_full()
                        .px(px(14.0))
                        .py(px(10.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.md)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .child({
                            let frame = AppIconFrame::new(identity.display_name.clone())
                                .app_id(app_id.clone())
                                .icon_bg(identity.icon_bg.clone())
                                .remote_url_hint(identity.icon.clone())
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
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.md)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .child(identity.display_name),
                                        )
                                        .when(identity.show_id, |r| {
                                            r.child(
                                                div()
                                                    .font_family(theme.mono_font_family.clone())
                                                    .text_size(theme.typography.xs)
                                                    .text_color(palette.text_tertiary)
                                                    .truncate()
                                                    .child(app_id),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(StatusTag::new(read_label).tone(NoticeTone::Info))
                                        .child(
                                            div()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(dismissed_label),
                                        ),
                                ),
                        )
                        .child(
                            Button::new(("rule-restore-watch-btn", wix))
                                .secondary()
                                .xsmall()
                                .label(SharedString::from(t(locale, "rules.restore_reminder")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.restore_watch_alert(&id_restore, cx);
                                })),
                        )
                        .into_any_element(),
                );
            }

            v_flex()
                .w_full()
                .gap(px(8.0))
                .children(rows)
                .into_any_element()
        };

        let body = v_flex()
            .w_full()
            .when_some(add_panel, |col, panel| col.child(panel))
            .child(tabs_bar)
            .child(div().w_full().p(px(20.0)).child(list_body))
            .into_any_element();

        let notice_entry = self.notice.read(cx).feedback().cloned();
        let footer = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .bg(palette.card_bg_subtle)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when_some(notice_entry, |slot, fb| {
                        slot.child(InlineNotice::new(fb.tone, fb.text).size(InlineNoticeSize::Sm))
                    }),
            )
            .child(
                Button::new("rules-done-btn")
                    .primary()
                    .label(SharedString::from(t(locale, "rules.done")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(cx);
                    })),
            )
            .into_any_element();

        ModalShell::new("yezi-rules-manager-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(760.0))
            .max_height(Some(px(640.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}
