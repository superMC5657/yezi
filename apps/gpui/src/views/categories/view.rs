//! `CategoriesView` 的渲染层。

use super::*;
use crate::components::app_card::CardFocus as _;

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

        let selected_cat = self.selected_category.clone();
        let current_slot = selected_cat.as_deref().and_then(|cid| {
            CATEGORY_DEFINITIONS
                .iter()
                .position(|meta| meta.id.eq_ignore_ascii_case(cid))
        });
        let current_meta = current_slot.map(|slot| CATEGORY_DEFINITIONS[slot]);
        let (platform_empty, selected_count, hall) = {
            let store = self.app_store.read(cx);
            let filter = &store.platform_filter;
            let selected_count = current_slot.map_or(0, |slot| {
                store.catalog.category_count(
                    &CATEGORY_KEYS,
                    &filter.selected_platforms,
                    &filter.resolved_other_ids,
                    slot,
                )
            });
            let hall = selected_cat.is_none().then(|| {
                store.catalog.category_stats(
                    &CATEGORY_KEYS,
                    &filter.selected_platforms,
                    &filter.resolved_other_ids,
                )
            });
            (filter.is_empty(), selected_count, hall)
        };
        let total_count = hall.as_ref().map_or(0, |stats| stats.total_count);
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
            .my(px(16.0))
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Icon::new(current_meta.map(|m| m.icon).unwrap_or(YeziIcon::Tag))
                            .size(px(18.0))
                            .text_color(palette.text_primary),
                    )
                    .child(
                        div()
                            .text_color(palette.text_primary)
                            .text_size(theme.typography.base)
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
                        .h(theme.space(28.0))
                        .px(px(8.0))
                        .text_size(theme.typography.sm)
                        .icon(Icon::new(YeziIcon::ArrowLeft).size(px(13.0)))
                        .label(t(locale, "categories.back_to_hall").to_string())
                        .on_click(move |_, _, cx| {
                            let _ = view_back.update(cx, |this, cx| {
                                this.select_category(None, cx);
                            });
                        }),
                )
            });

        if let Some(stats) = hall {
            // 分类大厅态：Bento 预览只查最高的几行，不复制目录。
            let stats_len = CATEGORY_DEFINITIONS.len();
            let max_count = stats.max_count;
            let store = self.app_store.read(cx);
            let card_elements: Vec<AnyElement> = CATEGORY_DEFINITIONS
                .iter()
                .enumerate()
                .map(|(idx, meta)| {
                    let cat_id = meta.id;
                    let count = stats.count(idx);
                    let previews = || {
                        stats
                            .preview(idx)
                            .iter()
                            .filter_map(|&i| store.catalog.full_merged_catalog_apps.get(i))
                    };
                    let is_featured = idx < 2;
                    let is_featured_wide = is_featured && cols == 4;
                    let view_pick = cx.entity().downgrade();
                    let count_text: SharedString = if count > 0 {
                        t_args(
                            locale,
                            "categories.apps_available",
                            &[("count", &count.to_string())],
                        )
                        .into()
                    } else {
                        t(locale, "categories.no_apps_for_platform").into()
                    };
                    let share_pct = if max_count > 0 && count > 0 {
                        (count as f32 / max_count as f32).clamp(0.14, 1.0)
                    } else {
                        0.0
                    };
                    let name_limit = if is_featured { 3 } else { 2 };
                    let preview_names: SharedString = previews()
                        .take(name_limit)
                        .map(|a| a.core.name.clone())
                        .collect::<Vec<_>>()
                        .join(" · ")
                        .into();
                    let card_group: SharedString = format!("cat-card-{cat_id}").into();
                    let card_pad = if is_featured_wide { 20.0 } else { 16.0 };
                    let card_min_h = if is_featured { 156.0 } else { 148.0 };
                    let top_gap = if is_featured_wide { 12.0 } else { 8.0 };
                    let tile_size = if is_featured { 48.0 } else { 40.0 };
                    let tile_icon_size = if is_featured { 20.0 } else { 18.0 };
                    let title_size = if is_featured {
                        theme.typography.lg
                    } else {
                        theme.typography.md
                    };
                    let meta_right_gap = if is_featured_wide { 6.0 } else { 4.0 };
                    let track_w = if is_featured { 64.0 } else { 44.0 };

                    v_flex()
                        .id(SharedString::from(format!("category-card-{cat_id}")))
                        .group(card_group.clone())
                        .card_focus(palette.brand_primary, t(locale, meta.name_key))
                        .w_full()
                        .h_full()
                        .min_h(px(card_min_h))
                        .min_w_0()
                        .p(px(card_pad))
                        .gap(px(12.0))
                        .rounded(theme.radii.lg)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
                        .when(!theme.is_dark(), |d| d.shadow_2xs())
                        .when(count == 0, |this| this.opacity(0.58))
                        .cursor_pointer()
                        .hover(|s| {
                            s.bg(palette.bg_card_hover)
                                .border_color(palette.border_highlight)
                        })
                        .on_click(move |_, _, cx| {
                            let _ = view_pick.update(cx, |this, cx| {
                                this.select_category(Some(cat_id.to_string()), cx);
                            });
                        })
                        .child(
                            h_flex()
                                .items_start()
                                .justify_between()
                                .gap(px(top_gap))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(top_gap))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .size(px(tile_size))
                                                .rounded(theme.radii.lg)
                                                .bg(palette.bg_fill_control)
                                                .text_color(palette.text_secondary)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .group_hover(card_group.clone(), |s| {
                                                    s.bg(palette.bg_fill_control_hover)
                                                        .text_color(palette.text_primary)
                                                })
                                                .child(
                                                    Icon::new(meta.icon).size(px(tile_icon_size)),
                                                ),
                                        )
                                        .child(
                                            v_flex()
                                                .min_w_0()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_color(palette.text_primary)
                                                        .text_size(title_size)
                                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                        .child(
                                                            t(locale, meta.name_key).to_string(),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .font_family(theme.mono_font_family.clone())
                                                        .text_color(palette.text_tertiary)
                                                        .text_size(px(10.0
                                                            * theme.ui_scale.factor()
                                                            * theme.font_scale.factor()))
                                                        .child(format!("/{cat_id}")),
                                                ),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(meta_right_gap))
                                        .flex_shrink_0()
                                        .child(
                                            div()
                                                .text_color(palette.text_tertiary)
                                                .text_size(theme.typography.xs)
                                                .font_features(
                                                    crate::components::count_badge::tabular_nums(),
                                                )
                                                .group_hover(card_group.clone(), |s| {
                                                    s.text_color(palette.text_secondary)
                                                })
                                                .child(count_text),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .text_color(palette.text_tertiary)
                                                .opacity(0.55)
                                                .group_hover(card_group.clone(), |s| {
                                                    s.opacity(1.0).text_color(palette.text_primary)
                                                })
                                                .child(
                                                    Icon::new(YeziIcon::ArrowUpRight)
                                                        .size(px(14.0)),
                                                ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_color(palette.text_secondary)
                                .text_size(theme.typography.sm)
                                .line_height(relative(1.5))
                                .line_clamp(2)
                                .child(t(locale, meta.desc_key).to_string()),
                        )
                        .child(
                            h_flex()
                                .mt_auto()
                                .pt(px(12.0))
                                .border_t_1()
                                .border_color(palette.border_subtle)
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .flex_1()
                                        .min_w_0()
                                        .when(!stats.preview(idx).is_empty(), |this| {
                                            this.child(h_flex().items_center().children(
                                                previews().enumerate().map(|(i, app)| {
                                                    let src = app.core.icon.trim();
                                                    let mut icon = crate::components::AppIcon::new(
                                                        app.core.name.clone(),
                                                    )
                                                    .app_id(app.core.id.clone())
                                                    .size(px(22.0))
                                                    .radius(theme.radii.sm);
                                                    if crate::stores::is_remote_http_url(src) {
                                                        icon =
                                                            icon.remote_url_hint(src.to_string());
                                                    } else if !src.is_empty() {
                                                        icon = icon.local_path(
                                                            std::path::PathBuf::from(src),
                                                        );
                                                    }
                                                    div()
                                                        .when(i > 0, |d| d.ml(px(-6.0)))
                                                        .rounded(theme.radii.sm)
                                                        .border_1()
                                                        .border_color(palette.bg_card)
                                                        .overflow_hidden()
                                                        .child(icon)
                                                }),
                                            ))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(palette.text_tertiary)
                                                    .text_size(theme.typography.xs)
                                                    .child(preview_names),
                                            )
                                        })
                                        .when(count == 0, |this| {
                                            this.child(
                                                div()
                                                    .size(px(6.0))
                                                    .rounded_full()
                                                    .bg(palette.border_default),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .w(px(track_w))
                                        .h(px(4.0))
                                        .rounded(theme.radii.pill)
                                        .bg(palette.border_subtle)
                                        .overflow_hidden()
                                        .when(share_pct > 0.0, |this| {
                                            this.child(
                                                div()
                                                    .h_full()
                                                    .w(relative(share_pct))
                                                    .rounded(theme.radii.pill)
                                                    .bg(palette.brand_primary)
                                                    .opacity(0.7)
                                                    .group_hover(card_group.clone(), |s| {
                                                        s.opacity(1.0)
                                                    }),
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
                .child(width_probe)
                .child(header)
                .when(platform_empty || stats.visible_count == 0, |this| {
                    this.child(
                        div().mb(px(16.0)).child(
                            FilterEmptyState::new(
                                "categories-hall-filter-reset",
                                t(locale, "categories.no_apps_device_filter").to_string(),
                                t(locale, "categories.reset_device_filter").to_string(),
                                move |_, _, cx| {
                                    store_reset_hall
                                        .update(cx, |s, cx| s.reset_platform_filter(cx));
                                },
                            )
                            .description(
                                t(locale, "categories.no_apps_device_filter_desc").to_string(),
                            ),
                        ),
                    )
                })
                .child(
                    v_flex()
                        .w_full()
                        .mb(px(24.0))
                        .gap(px(16.0))
                        .children(rows.into_iter().map(|row| {
                            h_flex().w_full().items_stretch().gap(px(16.0)).children(
                                row.into_iter().map(|el| div().flex_1().min_w_0().child(el)),
                            )
                        })),
                )
                .into_any_element();
        }

        // 单分类详情态
        let store = self.app_store.read(cx);
        let visible_keys: Vec<String> = self
            .paged_ids
            .iter()
            .filter(|id| self.candidates.lookup(store, id).is_some())
            .cloned()
            .collect();
        let settled = !self.loading && !self.error;
        let show_empty = platform_empty || (settled && !self.has_more && visible_keys.is_empty());
        let visible_rc = Rc::new(visible_keys);
        let row_count = visible_rc.len();

        v_flex()
            .id("categories-detail-view")
            .w_full()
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
                    .variant(crate::components::FilterEmptyVariant::Secondary),
                )
            })
            .when(!show_empty && row_count > 0, |this| {
                let apps_clone = Rc::clone(&visible_rc);
                let store_clone = self.app_store.clone();
                let keys = visible_rc.clone();
                this.child(
                    AppRowList::new("categories-app-row-list", row_count, move |ix, _, cx| {
                        let key = &apps_clone[ix];
                        let app = store_clone.read(cx).catalog.merged_by_key(key).cloned()
                            .unwrap_or_else(|| crate::views::favorites::uncataloged_join::make_favorite_placeholder_summary(key, true));
                        AppCard::new(
                            SharedString::from(format!("cat-row-{ix}-{}", app.core.id)),
                            app,
                        )
                        .bind_app_store(store_clone.clone(), cx)
                    })
                    .row_key(move |ix| keys[ix].clone())
                    .sizing_behavior(ListSizingBehavior::Infer),
                )
            })
            .when(self.loading, |this| {
                this.child(
                    div()
                        .w_full()
                        .py(px(16.0))
                        .flex()
                        .justify_center()
                        .text_color(palette.text_secondary)
                        .text_size(theme.typography.base)
                        .child(t(locale, "categories.list_loading").to_string()),
                )
            })
            .when(self.error && !self.loading, |this| {
                this.child(
                    h_flex()
                        .w_full()
                        .py(px(16.0))
                        .gap(px(8.0))
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.base)
                                .child(t(locale, "categories.list_error").to_string()),
                        )
                        .child(
                            Button::new("categories-retry-btn")
                                .secondary()
                                .h(theme.space(28.0))
                                .px(px(8.0))
                                .text_size(theme.typography.sm)
                                .label(t(locale, "categories.retry").to_string())
                                .on_click(move |_, _, cx| {
                                    let _ = view_retry.update(cx, |this, cx| this.retry(cx));
                                }),
                        ),
                )
            })
            .when(!show_empty && self.has_more && settled, |this| {
                this.child(
                    div()
                        .w_full()
                        .pt(px(8.0))
                        .pb(px(24.0))
                        .flex()
                        .justify_center()
                        .child(
                            Button::new("categories-load-more")
                                .secondary()
                                .h(theme.space(30.0))
                                .px(px(12.0))
                                .text_size(theme.typography.base)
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
