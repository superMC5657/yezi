//! `CategoriesView` 的渲染层。

use super::*;
use crate::components::app_card::CardFocus as _;
use crate::i18n::t_static;

impl CategoriesView {
    pub(super) fn selected_header_count(&self, current_slot: Option<usize>, cx: &App) -> usize {
        let store = self.app_store.read(cx);
        let filter = &store.platform_filter;
        current_slot.map_or_else(
            || self.current_category_count(cx),
            |slot| {
                store.catalog.category_count(
                    &CATEGORY_KEYS,
                    &filter.selected_platforms,
                    &filter.resolved_other_ids,
                    slot,
                )
            },
        )
    }
}

impl Render for CategoriesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            let selected_count = self.selected_header_count(current_slot, cx);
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

        let view_back = cx.entity().downgrade();
        let view_reset = cx.entity().downgrade();
        let view_retry = cx.entity().downgrade();
        let view_more = cx.entity().downgrade();
        let store_reset_hall = self.app_store.clone();
        let store_reset_sub = self.app_store.clone();

        let mut header = PageHeader::new(
            current_meta
                .map(|m| t_static(locale, m.name_key))
                .or_else(|| selected_cat.clone().map(SharedString::from))
                .unwrap_or_else(|| t_static(locale, "categories.title")),
        )
        .count(if selected_cat.is_some() {
            selected_count
        } else {
            total_count
        });
        if let Some(meta) = current_meta {
            header = header.icon(meta.icon);
        }
        if selected_cat.is_some() {
            header = header.actions(
                Button::new("categories-back-to-hall")
                    .secondary()
                    .h(theme.space(28.0))
                    .px(px(8.0))
                    .text_size(theme.typography.sm)
                    .icon(Icon::new(YeziIcon::ArrowLeft).size(px(13.0)))
                    .label(t_static(locale, "categories.back_to_hall"))
                    .on_click(move |_, _, cx| {
                        let _ = view_back.update(cx, |this, cx| {
                            this.select_category(None, cx);
                        });
                    }),
            );
        }

        if let Some(stats) = hall {
            // 分类大厅态：代表应用只查各分类最高的几行，不复制目录。
            let store = self.app_store.read(cx);
            let cards: Vec<AnyElement> = CATEGORY_DEFINITIONS
                .iter()
                .enumerate()
                .map(|(idx, meta)| {
                    let cat_id = meta.id;
                    let count = stats.count(idx);
                    let view_pick = cx.entity().downgrade();
                    let card_group: SharedString = format!("cat-card-{cat_id}").into();
                    let (name_color, desc_color) = if count > 0 {
                        (palette.text_primary, palette.text_secondary)
                    } else {
                        (palette.text_tertiary, palette.text_tertiary)
                    };
                    let icons: Vec<AppIconFrame> = stats
                        .preview(idx)
                        .iter()
                        .filter_map(|&i| store.catalog.full_merged_catalog_apps.get(i))
                        .map(|app| {
                            AppIconFrame::new(app.core.name.clone())
                                .app_id(app.core.id.clone())
                                .size(AppIconFrameSize::Lg)
                                .icon_source(&app.core.icon)
                        })
                        .collect();

                    h_flex()
                        .id(SharedString::from(format!("category-card-{cat_id}")))
                        .debug_selector(|| format!("category-card-{cat_id}"))
                        .group(card_group.clone())
                        .card_focus(palette.focus_ring, t(locale, meta.name_key))
                        .size_full()
                        .min_h(theme.space(96.0))
                        .px(theme.space(20.0))
                        .py(theme.space(16.0))
                        .gap(theme.space(16.0))
                        .rounded(theme.radii.xl)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_card)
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
                            div()
                                .flex_shrink_0()
                                .text_color(palette.text_tertiary)
                                .group_hover(card_group, |s| s.text_color(palette.text_primary))
                                .child(Icon::new(meta.icon).size(theme.space(20.0))),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(theme.space(4.0))
                                .child(
                                    h_flex()
                                        .min_w_0()
                                        .gap(theme.space(8.0))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(name_color)
                                                .text_size(theme.typography.lg)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .child(t_static(locale, meta.name_key)),
                                        )
                                        .child(CountBadge::new(count).hide_zero(true)),
                                )
                                .child(
                                    div()
                                        .text_color(desc_color)
                                        .text_size(theme.typography.sm)
                                        .line_height(relative(1.5))
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .child(t_static(locale, meta.desc_key)),
                                ),
                        )
                        .child(if count > 0 {
                            h_flex()
                                .flex_shrink_0()
                                .gap(theme.space(8.0))
                                .children(icons)
                        } else {
                            div()
                                .flex_shrink_0()
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.sm)
                                .child(t_static(locale, "categories.no_apps_for_platform"))
                        })
                        .into_any_element()
                })
                .collect();

            return v_flex()
                .id("categories-hall-view")
                .w_full()
                .child(header)
                .when(platform_empty || stats.visible_count == 0, |this| {
                    this.child(
                        div().mb(px(16.0)).child(
                            FilterEmptyState::new(
                                "categories-hall-filter-reset",
                                t_static(locale, "categories.no_apps_device_filter"),
                                t_static(locale, "categories.reset_device_filter"),
                                move |_, _, cx| {
                                    store_reset_hall
                                        .update(cx, |s, cx| s.reset_platform_filter(cx));
                                },
                            )
                            .description(t_static(locale, "categories.no_apps_device_filter_desc")),
                        ),
                    )
                })
                .child(div().w_full().mb(px(24.0)).child(CardGrid::new(
                    "categories-hall-grid",
                    cards,
                    CardSize::Wide,
                )))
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
                        t_static(locale, "categories.category_empty_for_platform"),
                        t_static(locale, "categories.reset_device_filter"),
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
                        .child(t_static(locale, "categories.list_loading")),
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
                                .child(t_static(locale, "categories.list_error")),
                        )
                        .child(
                            Button::new("categories-retry-btn")
                                .secondary()
                                .h(theme.space(28.0))
                                .px(px(8.0))
                                .text_size(theme.typography.sm)
                                .label(t_static(locale, "categories.retry"))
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
                                .label(t_static(locale, "categories.load_more"))
                                .on_click(move |_, _, cx| {
                                    let _ = view_more.update(cx, |this, cx| this.load_more(cx));
                                }),
                        ),
                )
            })
            .into_any_element()
    }
}
