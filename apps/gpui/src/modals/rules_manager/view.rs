//! `RulesManagerModal` 的渲染层（1:1 对齐 Tauri `RulesManagerModal.tsx`）。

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

        let add_toggle_btn = Button::new("rules-toggle-add-btn")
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
            .small()
            .h(px(28.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.is_add_open = !this.is_add_open;
                cx.notify();
            }));

        let weak_entity = cx.weak_entity();
        let add_panel = if self.is_add_open {
            let inst_count_s = installed_apps.len().to_string();
            let current_target_label: String = self
                .selected_installed_id
                .as_deref()
                .and_then(|sel| {
                    let key = canonical_lookup_id(sel);
                    installed_apps
                        .iter()
                        .find(|a| canonical_lookup_id(&a.app_id) == key)
                })
                .map(|inst| {
                    if inst.version.trim().is_empty() {
                        inst.app_name.clone()
                    } else {
                        format!("{} v{}", inst.app_name, strip_version_prefix(&inst.version))
                    }
                })
                .unwrap_or_else(|| t(locale, "rules.form_custom_input_placeholder").to_string());

            let mut target_items: Vec<FlyoutMenuItem> = Vec::with_capacity(installed_apps.len() + 2);
            let weak_custom = weak_entity.clone();
            target_items.push(
                FlyoutMenuItem::action(
                    t(locale, "rules.form_custom_input_placeholder"),
                    move |_, _, cx| {
                        let _ = weak_custom.update(cx, |m, cx| {
                            m.selected_installed_id = None;
                            cx.notify();
                        });
                    },
                )
                .checked(self.selected_installed_id.is_none()),
            );
            if !installed_apps.is_empty() {
                target_items.push(FlyoutMenuItem::separator());
                for inst in &installed_apps {
                    let aid = inst.app_id.clone();
                    let active = self.selected_installed_id.as_deref().is_some_and(|s| {
                        canonical_lookup_id(s) == canonical_lookup_id(&inst.app_id)
                    });
                    let label = if inst.version.trim().is_empty() {
                        inst.app_name.clone()
                    } else {
                        format!("{} v{}", inst.app_name, strip_version_prefix(&inst.version))
                    };
                    let weak = weak_entity.clone();
                    target_items.push(
                        FlyoutMenuItem::action(label, move |_, _, cx| {
                            let _ = weak.update(cx, |m, cx| {
                                m.selected_installed_id = Some(aid.clone());
                                cx.notify();
                            });
                        })
                        .checked(active),
                    );
                }
            }

            let target_trigger = Button::new("rules-target-app-select")
                .secondary()
                .h(px(30.0))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(div().truncate().child(current_target_label))
                        .child(Icon::new(YeziIcon::ChevronDown).size(px(13.0))),
                );

            Some(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .px(px(20.0))
                    .py(px(16.0))
                    .gap(px(12.0))
                    .bg(palette.card_bg_subtle)
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(theme.typography.base)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(
                                Icon::new(YeziIcon::Plus)
                                    .size(px(14.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(t(locale, "rules.form_manual_title")),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(theme.typography.sm)
                                            .font_weight(FONT_WEIGHT_MEDIUM)
                                            .text_color(palette.text_primary)
                                            .child(t(locale, "rules.form_step_target")),
                                    )
                                    .when(!installed_apps.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
                                                .child(t_args(
                                                    locale,
                                                    "rules.form_select_installed",
                                                    &[("count", inst_count_s.as_str())],
                                                )),
                                        )
                                    }),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap(px(8.0))
                                    .when(!installed_apps.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .w(px(240.0))
                                                .child(
                                                    FlyoutMenu::new(target_trigger)
                                                        .items(target_items),
                                                ),
                                        )
                                    })
                                    .when(self.selected_installed_id.is_none(), |row| {
                                        row.child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(Input::new(&self.custom_id_input).h(px(30.0))),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "rules.form_step_action")),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_wrap()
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
                                    .when(self.rule_type == ManualRuleType::Skip, |row| {
                                        row.child(
                                            div().w(px(220.0)).child(
                                                Input::new(&self.skip_version_input).h(px(30.0)),
                                            ),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap(px(8.0))
                            .child(
                                Button::new("rules-add-cancel")
                                    .secondary()
                                    .h(px(30.0))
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
                                    .h(px(30.0))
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
            .flex_shrink_0()
            .px(px(20.0))
            .py(px(12.0))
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
                div().w(px(200.0)).child(
                    Input::new(&self.search_input)
                        .h(px(30.0))
                        .prefix(
                            Icon::new(YeziIcon::Search)
                                .size(px(13.0))
                                .text_color(palette.text_tertiary),
                        ),
                ),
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
                        .p(px(12.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .hover(|h| h.bg(palette.bg_hover))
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
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.base)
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
                                            r.child(
                                                div().max_w(px(220.0)).overflow_hidden().child(
                                                    StatusTag::new(lbl)
                                                        .tone(NoticeTone::Warning)
                                                        .icon(YeziIcon::SkipForward),
                                                ),
                                            )
                                        })
                                        .when(rule.is_frozen, |r| {
                                            r.child(
                                                StatusTag::new(t(locale, "rules.badge_frozen"))
                                                    .brand_accent()
                                                    .icon(YeziIcon::Lock),
                                            )
                                        })
                                        .when(rule.is_hidden, |r| {
                                            r.child(
                                                StatusTag::new(t(locale, "rules.badge_hidden"))
                                                    .icon(YeziIcon::EyeOff),
                                            )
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
                        .p(px(12.0))
                        .gap(px(12.0))
                        .items_center()
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .hover(|h| h.bg(palette.bg_hover))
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
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(theme.typography.base)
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
                                        .child(
                                            div().max_w(px(220.0)).overflow_hidden().child(
                                                StatusTag::new(read_label)
                                                    .tone(NoticeTone::Success)
                                                    .icon(YeziIcon::Eye),
                                            ),
                                        )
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
                .gap(px(4.0))
                .children(rows)
                .into_any_element()
        };

        // 固定新增表单与筛选工具栏，仅规则列表区域滚动
        let body = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .when_some(add_panel, |col, panel| col.child(panel))
            .child(tabs_bar)
            .child(
                div()
                    .id("rules-list-area-scroll")
                    .flex_1()
                    .min_h(px(160.0))
                    .w_full()
                    .overflow_y_scrollbar()
                    .px(px(20.0))
                    .py(px(16.0))
                    .child(list_body),
            )
            .into_any_element();

        let notice_entry = self.notice.read(cx).feedback().cloned();
        let footer = h_flex()
            .w_full()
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
                    .h(px(30.0))
                    .label(SharedString::from(t(locale, "rules.done")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(cx);
                    })),
            )
            .into_any_element();

        let vh = f32::from(window.viewport_size().height);
        let fixed_h = (vh * 0.86).min(640.0).min((vh - 32.0).max(260.0));

        ModalShell::new("yezi-rules-manager-modal")
            .focus_handle(self.focus_handle.clone())
            .size(ModalSize::Lg)
            .fixed_height(px(fixed_h))
            .padding(px(0.0))
            .scrollable_body(false)
            .title(t(locale, "rules.title"))
            .header_extra(add_toggle_btn)
            .on_close(cx.listener(|this, _, _, cx| {
                this.close(cx);
            }))
            .body(body)
            .footer(footer)
    }
}
