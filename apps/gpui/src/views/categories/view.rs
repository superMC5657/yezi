//! `CategoriesView` 的渲染层。

use super::*;

impl Render for CategoriesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let initial_cols = featured_grid_columns(
            f32::from(window.viewport_size().width),
            FeaturedGridVariant::Standard,
        );
        let cols_state = window.use_keyed_state("categories-bento-cols", cx, |_, _| initial_cols);
        let cols = *cols_state.read(cx);
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let (platform_empty, filtered_apps) = {
            let s = self.app_store.read(cx);
            (
                s.platform_filter.is_empty(),
                s.catalog_platform_filtered_apps(),
            )
        };
        let (stats, max_count, total_count) = compute_category_stats(&filtered_apps);
        let selected_cat = self.selected_category.clone();
        let current_meta = selected_cat.as_deref().and_then(|cid| {
            CATEGORY_DEFINITIONS
                .iter()
                .find(|m| m.id.eq_ignore_ascii_case(cid))
                .copied()
        });
        let selected_count = selected_cat
            .as_deref()
            .and_then(|cid| stats.iter().find(|e| e.meta.id == cid).map(|e| e.count))
            .unwrap_or(0);
        let cols_for_probe = cols_state.clone();
        let width_probe = canvas(
            move |bounds, _, cx| {
                let w = f32::from(bounds.size.width);
                let next_cols = featured_grid_columns(w, FeaturedGridVariant::Standard);
                if *cols_for_probe.read(cx) != next_cols {
                    let st = cols_for_probe.clone();
                    cx.defer(move |cx| {
                        st.update(cx, |c, cx| {
                            if *c != next_cols {
                                *c = next_cols;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .w_full()
        .h(px(0.0));

        let view_back = cx.entity().downgrade();
        let view_reset = cx.entity().downgrade();
        let view_retry = cx.entity().downgrade();
        let view_more = cx.entity().downgrade();
        let store_reset_hall = self.app_store.clone();
        let store_reset_sub = self.app_store.clone();

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Icon::new(current_meta.map(|m| m.icon).unwrap_or(YeziIcon::Tag))
                            .size(px(17.0))
                            .text_color(if current_meta.is_some() {
                                palette.brand_primary
                            } else {
                                palette.text_primary
                            }),
                    )
                    .child(
                        div()
                            .text_color(palette.text_primary)
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .child(
                                current_meta
                                    .map(|m| t(locale, m.name_key).to_string())
                                    .unwrap_or_else(|| t(locale, "categories.title").to_string()),
                            ),
                    )
                    .child(CountBadge::new(if selected_cat.is_some() {
                        selected_count
                    } else {
                        total_count
                    })),
            )
            .when(selected_cat.is_some(), |this| {
                this.child(
                    Button::new("categories-back-to-hall")
                        .secondary()
                        .small()
                        .compact()
                        .icon(Icon::new(YeziIcon::ArrowLeft).size(px(13.0)))
                        .label(t(locale, "categories.back_to_hall").to_string())
                        .on_click(move |_, _, cx| {
                            let _ = view_back.update(cx, |this, cx| {
                                this.select_category(None, cx);
                            });
                        }),
                )
            });

        if selected_cat.is_none() {
            // 分类大厅态：12 栅格 Bento（4 列时 2+4+4，余数行置顶加宽，无空槽）
            let stats_len = stats.len();
            let card_elements: Vec<AnyElement> = stats
                .into_iter()
                .map(|stat| {
                    let cat_id = stat.meta.id;
                    let view_pick = cx.entity().downgrade();
                    let count_text: SharedString = if stat.count > 0 {
                        t_args(
                            locale,
                            "categories.apps_available",
                            &[("count", &stat.count.to_string())],
                        )
                        .into()
                    } else {
                        t(locale, "categories.no_apps_for_platform").into()
                    };
                    let share_pct = if max_count > 0 && stat.count > 0 {
                        (stat.count as f32 / max_count as f32).clamp(0.14, 1.0)
                    } else {
                        0.0
                    };
                    let preview_names: SharedString = stat
                        .preview_apps
                        .iter()
                        .map(|a| a.core.name.clone())
                        .collect::<Vec<_>>()
                        .join(" · ")
                        .into();

                    v_flex()
                        .id(SharedString::from(format!("category-card-{cat_id}")))
                        .w_full()
                        .min_w_0()
                        .p(px(14.0))
                        .gap(px(10.0))
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(palette.border_default)
                        .bg(palette.bg_card)
                        .when(stat.count == 0, |this| this.opacity(0.6))
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(palette.bg_hover)
                                .border_color(palette.border_highlight)
                        })
                        .on_click(move |_, _, cx| {
                            let _ = view_pick.update(cx, |this, cx| {
                                this.select_category(Some(cat_id.to_string()), cx);
                            });
                        })
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .size(px(34.0))
                                                .rounded(theme.radii.md)
                                                .border_1()
                                                .border_color(palette.border_subtle)
                                                .bg(palette.bg_fill_control)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .child(
                                                    Icon::new(stat.meta.icon)
                                                        .size(px(17.0))
                                                        .text_color(palette.text_primary),
                                                ),
                                        )
                                        .child(
                                            v_flex()
                                                .min_w_0()
                                                .gap(px(1.0))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_color(palette.text_primary)
                                                        .text_size(theme.typography.base)
                                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                        .child(
                                                            t(locale, stat.meta.name_key)
                                                                .to_string(),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(palette.text_tertiary)
                                                        .text_size(theme.typography.xs)
                                                        .child(format!("/{cat_id}")),
                                                ),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .flex_shrink_0()
                                        .child(
                                            div()
                                                .text_color(palette.text_secondary)
                                                .text_size(theme.typography.xs)
                                                .font_weight(FONT_WEIGHT_MEDIUM)
                                                .child(count_text),
                                        )
                                        .child(
                                            Icon::new(YeziIcon::ArrowUpRight)
                                                .size(px(13.0))
                                                .text_color(palette.text_tertiary),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_color(palette.text_secondary)
                                .text_size(theme.typography.sm)
                                .line_height(relative(1.4))
                                .truncate()
                                .child(t(locale, stat.meta.desc_key).to_string()),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .pt(px(2.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .flex_1()
                                        .min_w_0()
                                        .when(!stat.preview_apps.is_empty(), |this| {
                                            this.child(
                                                h_flex().items_center().gap(px(4.0)).children(
                                                    stat.preview_apps.into_iter().map(|app| {
                                                        let mut frame = AppIconFrame::new(
                                                            app.core.name.clone(),
                                                        )
                                                        .app_id(app.core.id.clone())
                                                        .size(AppIconFrameSize::Sm);
                                                        frame = frame.icon_source(&app.core.icon);
                                                        frame
                                                    }),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(palette.text_tertiary)
                                                    .text_size(theme.typography.xs)
                                                    .child(preview_names),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .w(px(56.0))
                                        .h(px(4.0))
                                        .rounded(theme.radii.pill)
                                        .bg(palette.bg_fill_control)
                                        .overflow_hidden()
                                        .when(share_pct > 0.0, |this| {
                                            this.child(
                                                div()
                                                    .h_full()
                                                    .w(relative(share_pct))
                                                    .rounded(theme.radii.pill)
                                                    .bg(palette.brand_primary),
                                            )
                                        }),
                                ),
                        )
                        .into_any_element()
                })
                .collect();

            let mut cards_iter = card_elements.into_iter();
            let rows: Vec<Vec<AnyElement>> = bento_row_sizes(stats_len, cols)
                .into_iter()
                .map(|n| cards_iter.by_ref().take(n).collect())
                .collect();

            return v_flex()
                .id("categories-hall-view")
                .w_full()
                .gap(px(14.0))
                .child(width_probe)
                .child(header)
                .when(platform_empty || filtered_apps.is_empty(), |this| {
                    this.child(
                        FilterEmptyState::new(
                            "categories-hall-filter-reset",
                            t(locale, "categories.no_apps_device_filter").to_string(),
                            t(locale, "categories.reset_device_filter").to_string(),
                            move |_, _, cx| {
                                store_reset_hall.update(cx, |s, cx| s.reset_platform_filter(cx));
                            },
                        )
                        .icon(YeziIcon::Tag)
                        .description(
                            t(locale, "categories.no_apps_device_filter_desc").to_string(),
                        ),
                    )
                })
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(10.0))
                        .children(rows.into_iter().map(|row| {
                            h_flex().w_full().gap(px(10.0)).children(
                                row.into_iter().map(|el| div().flex_1().min_w_0().child(el)),
                            )
                        })),
                )
                .into_any_element();
        }

        // 单分类详情态
        let store = self.app_store.read(cx);
        let visible_apps: Vec<AppSummary> = self
            .paged_ids
            .iter()
            .filter_map(|id| self.candidates.lookup(store, id).cloned())
            .collect();
        let settled = !self.loading && !self.error;
        let show_empty = platform_empty || (settled && !self.has_more && visible_apps.is_empty());
        let visible_rc = Rc::new(visible_apps);
        let row_count = visible_rc.len();

        v_flex()
            .id("categories-detail-view")
            .w_full()
            .gap(px(14.0))
            .child(header)
            .when(show_empty, |this| {
                this.child(
                    FilterEmptyState::new(
                        "categories-sub-filter-reset",
                        t(locale, "categories.category_empty_for_platform").to_string(),
                        t(locale, "categories.reset_device_filter").to_string(),
                        move |_, _, cx| {
                            store_reset_sub.update(cx, |s, cx| s.reset_platform_filter(cx));
                            let _ = view_reset.update(cx, |this, cx| {
                                this.select_category(None, cx);
                            });
                        },
                    )
                    .icon(YeziIcon::Tag),
                )
            })
            .when(!show_empty && row_count > 0, |this| {
                let apps_clone = Rc::clone(&visible_rc);
                let store_clone = self.app_store.clone();
                let keys = visible_rc.clone();
                this.child(
                    AppRowList::new("categories-app-row-list", row_count, move |ix, _, cx| {
                        let app = apps_clone[ix].clone();
                        AppCard::new(
                            SharedString::from(format!("cat-row-{ix}-{}", app.core.id)),
                            app,
                        )
                        .bind_app_store(store_clone.clone(), cx)
                    })
                    .row_key(move |ix| yezi_core::forge::canonical_lookup_id(&keys[ix].core.id))
                    .sizing_behavior(ListSizingBehavior::Infer),
                )
            })
            .when(self.loading, |this| {
                this.child(
                    div()
                        .w_full()
                        .py(px(14.0))
                        .flex()
                        .justify_center()
                        .text_color(palette.text_secondary)
                        .text_size(theme.typography.sm)
                        .child(t(locale, "categories.list_loading").to_string()),
                )
            })
            .when(self.error && !self.loading, |this| {
                this.child(
                    StatusBanner::new(
                        NoticeTone::Error,
                        t(locale, "categories.list_error").to_string(),
                    )
                    .icon(YeziIcon::AlertTriangle)
                    .action(
                        Button::new("categories-retry-btn")
                            .secondary()
                            .xsmall()
                            .compact()
                            .label(t(locale, "categories.retry").to_string())
                            .on_click(move |_, _, cx| {
                                let _ = view_retry.update(cx, |this, cx| this.retry(cx));
                            }),
                    ),
                )
            })
            .when(!show_empty && self.has_more && settled, |this| {
                this.child(
                    div().w_full().py(px(8.0)).flex().justify_center().child(
                        Button::new("categories-load-more")
                            .secondary()
                            .small()
                            .label(t(locale, "categories.load_more").to_string())
                            .on_click(move |_, _, cx| {
                                let _ = view_more.update(cx, |this, cx| this.load_more(cx));
                            }),
                    ),
                )
            })
            .into_any_element()
    }
}
