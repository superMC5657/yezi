//! `FeaturedView` 的渲染层。

use super::*;
use crate::components::app_card::CardFocus as _;
use crate::components::RevealOnFocus as _;
use gpui::{relative, StatefulInteractiveElement as _};

impl Render for FeaturedView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let (platform_empty, recent_rows) = {
            let store = self.app_store.read(cx);
            let plat_empty = store.platform_filter.is_empty()
                || (store.is_startup_loaded() && store.allowed_catalog_ids().is_empty());
            let filter = &store.platform_filter;
            let recents: Vec<AppSummary> = store
                .catalog
                .recently_viewed
                .iter()
                .map(|entry| &entry.summary)
                .filter(|row| {
                    !filter.is_empty()
                        && match_platform_set_with_loading(
                            Some(&row.core.id),
                            &row.core.platforms,
                            &filter.selected_platforms,
                            &filter.resolved_other_ids,
                        )
                })
                .take(recent_view_display_limit())
                .map(|row| {
                    let key = canonical_lookup_id(&row.core.id);
                    let base = Self::filtered_row(store, &key).unwrap_or(row);
                    annotate_is_cataloged(
                        base,
                        store.catalog.catalog_id_set(),
                        store.catalog.loaded_local_aliases(),
                    )
                })
                .collect();
            (plat_empty, recents)
        };

        if platform_empty {
            let store_reset = self.app_store.clone();
            return v_flex()
                .id("featured-filter-empty")
                .w_full()
                .pt(px(40.0))
                .child(
                    FilterEmptyState::new(
                        "featured-platform-reset",
                        t(locale, "featured.empty_title").to_string(),
                        t(locale, "featured.reset_device_filter").to_string(),
                        move |_, _, cx| {
                            store_reset.update(cx, |s, cx| s.reset_platform_filter(cx));
                        },
                    )
                    .icon(YeziIcon::Search)
                    .description(t(locale, "featured.empty_desc").to_string()),
                )
                .into_any_element();
        }

        let state = self
            .page
            .as_ref()
            .map(|p| p.profile_state)
            .unwrap_or(ProfileState::Off);
        let personalized = matches!(state, ProfileState::Warm | ProfileState::Rich);
        let show_picker = state == ProfileState::Cold && !self.picker_skipped;

        let hero_slots: &[FeaturedPick] = if show_picker {
            &[]
        } else {
            self.page.as_ref().map(|p| p.hero.as_slice()).unwrap_or(&[])
        };
        let main_hero = hero_slots.first().filter(|p| self.is_pick_visible(p));
        let side_hero: Vec<&FeaturedPick> = hero_slots
            .iter()
            .skip(1)
            .filter(|p| self.is_pick_visible(p))
            .collect();
        let has_any_hero = main_hero.is_some() || !side_hero.is_empty();

        let visible_shelves: Vec<&FeaturedShelf> = self
            .page
            .as_ref()
            .map(|p| {
                p.shelves
                    .iter()
                    .filter(|s| self.is_shelf_visible(s))
                    .collect()
            })
            .unwrap_or_default();

        let hero_title: SharedString = if personalized {
            t(locale, "featured.hero_title").into()
        } else {
            t(locale, "featured.hero_title_editorial").into()
        };

        let store_for_settings = self.app_store.clone();
        let store_for_recent = self.app_store.clone();

        let off_banner = (self.page.is_some()
            && state == ProfileState::Off
            && !self.off_hint_closed)
            .then(|| {
                StatusBanner::new(
                    NoticeTone::Info,
                    t(locale, "featured.status.off").to_string(),
                )
                .icon(YeziIcon::Lock)
                .actions([
                    Button::new("featured-turn-on-affinity")
                        .secondary()
                        .xsmall()
                        .compact()
                        .label(t(locale, "featured.status.turn_on").to_string())
                        .on_click(move |_, _, cx| {
                            store_for_settings.update(cx, |s, cx| {
                                s.navigate_with_focus(
                                    ViewType::Settings,
                                    Some(ViewFocus::SettingsAffinity),
                                    cx,
                                );
                            });
                        }),
                    Button::new("featured-dismiss-off-hint")
                        .ghost()
                        .xsmall()
                        .compact()
                        .icon(Icon::new(YeziIcon::X).size(px(12.0)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.off_hint_closed = true;
                            cx.notify();
                        })),
                ])
            });

        let picker_card = show_picker.then(|| {
            let view_toggle = cx.entity().downgrade();
            let view_save = cx.entity().downgrade();
            let view_skip = cx.entity().downgrade();
            InterestPicker::new(
                self.selected_interests.clone(),
                self.interest_empty_error,
                self.interest_saving,
                move |cat, _, cx| {
                    let _ = view_toggle.update(cx, |this, cx| {
                        this.interest_empty_error = false;
                        this.selected_interests =
                            crate::components::toggle_category(&this.selected_interests, cat);
                        cx.notify();
                    });
                },
                move |_, cx| {
                    let _ = view_save.update(cx, |this, cx| {
                        this.save_interests(cx);
                    });
                },
                move |_, cx| {
                    let _ = view_skip.update(cx, |this, cx| {
                        this.picker_skipped = true;
                        cx.notify();
                    });
                },
            )
        });

        let skeleton_banner = (self.page.is_none() && self.loading).then(|| {
            v_flex()
                .id("featured-skeleton")
                .w_full()
                .min_h(theme.space(super::hero_banner::HERO_MIN_HEIGHT))
                .justify_center()
                .px(px(28.0))
                .py(px(24.0))
                .rounded(theme.radii.xl)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.bg_hero_banner)
                .child(div().mb(px(8.0)).child(skeleton_box(
                    relative(0.38).into(),
                    px(12.0).into(),
                    cx,
                )))
                .child(skeleton_box(relative(0.78).into(), px(10.0).into(), cx))
        });

        let error_card = (self.page.is_none() && !self.loading && self.failed).then(|| {
            let view_retry = cx.entity().downgrade();
            EmptyState::new()
                .icon(YeziIcon::AlertTriangle)
                .title(t(locale, "latest.list_error").to_string())
                .action(
                    Button::new("featured-retry")
                        .secondary()
                        .h(theme.space(30.0))
                        .px(px(12.0))
                        .text_size(theme.typography.base)
                        .icon(Icon::new(YeziIcon::RefreshCw).size(px(14.0)))
                        .label(t(locale, "latest.retry").to_string())
                        .on_click(move |_, _, cx| {
                            let _ = view_retry.update(cx, |this, cx| {
                                this.rotate_batch(cx);
                            });
                        }),
                )
        });

        let side_only_hero_header = (main_hero.is_none() && !side_hero.is_empty()).then(|| {
            h_flex()
                .w_full()
                .mt(px(16.0))
                .mb(px(8.0))
                .items_center()
                .gap(px(6.0))
                .child(
                    Icon::new(YeziIcon::Award)
                        .size(px(16.0))
                        .text_color(palette.text_primary),
                )
                .child(
                    div()
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.base)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(hero_title.clone()),
                )
        });

        // 每个货架出两款，让陪衬图标来自不同分类。
        let hero_companions: Vec<_> = visible_shelves
            .iter()
            .flat_map(|shelf| {
                shelf
                    .items
                    .iter()
                    .filter(|p| self.is_pick_visible(p))
                    .take(2)
            })
            .map(|pick| self.pick_display(pick, locale, cx).0)
            .collect();
        let main_hero_el = main_hero.map(|pick| {
            let (row, reason) = self.pick_display(pick, locale, cx);
            let view_dismiss = cx.entity().downgrade();
            HeroBanner::new(
                SharedString::from(format!("featured-hero-{}", row.core.id)),
                row,
                hero_title.clone(),
                self.app_store.clone(),
            )
            .reason_text(reason)
            .companions(hero_companions)
            .on_dismiss(move |app, scope, _, cx| {
                let _ = view_dismiss.update(cx, |this, cx| {
                    this.dismiss_pick(app, scope, cx);
                });
            })
        });

        let side_hero_grid = (!side_hero.is_empty()).then(|| {
            let cards: Vec<AnyElement> = side_hero
                .iter()
                .enumerate()
                .map(|(ix, pick)| {
                    let (row, reason) = self.pick_display(pick, locale, cx);
                    let view_dismiss = cx.entity().downgrade();
                    ShelfCard::new(
                        SharedString::from(format!("hero-side-{ix}-{}", row.core.id)),
                        row,
                        self.app_store.clone(),
                    )
                    .reason_text(reason)
                    .on_dismiss(move |app, scope, _, cx| {
                        let _ = view_dismiss.update(cx, |this, cx| {
                            this.dismiss_pick(app, scope, cx);
                        });
                    })
                    .into_any_element()
                })
                .collect();
            CardGrid::new("featured-hero-side-grid", cards, CardSize::Compact).fill_last_row()
        });

        let shelf_elements: Vec<AnyElement> = visible_shelves
            .into_iter()
            .enumerate()
            .filter_map(|(s_idx, shelf)| {
                let cards: Vec<AnyElement> = shelf
                    .items
                    .iter()
                    .filter(|p| self.is_pick_visible(p))
                    .take(SHELF_CARD_MAX)
                    .enumerate()
                    .map(|(c_idx, pick)| {
                        let (row, reason) = self.pick_display(pick, locale, cx);
                        let view_dismiss = cx.entity().downgrade();
                        ShelfCard::new(
                            SharedString::from(format!("shelf-{s_idx}-{c_idx}-{}", row.core.id)),
                            row,
                            self.app_store.clone(),
                        )
                        .reason_text(reason)
                        .on_dismiss(move |app, scope, _, cx| {
                            let _ = view_dismiss.update(cx, |this, cx| {
                                this.dismiss_pick(app, scope, cx);
                            });
                        })
                        .into_any_element()
                    })
                    .collect();
                if cards.is_empty() {
                    return None;
                }

                let (icon, title, subtitle, action_opt) =
                    Self::shelf_header(shelf, personalized, locale, self.app_store.read(cx));
                let store_action = self.app_store.clone();
                let action_btn = action_opt.map(|(label, cat_opt)| {
                    h_flex()
                        .id(SharedString::from(format!("shelf-action-{s_idx}")))
                        .debug_selector(|| format!("shelf-action-{s_idx}"))
                        .card_focus(palette.focus_ring, label.clone())
                        .h(theme.space(26.0))
                        .px(px(8.0))
                        .gap(px(4.0))
                        .items_center()
                        .rounded(theme.radii.sm)
                        .text_color(palette.text_secondary)
                        .text_size(theme.typography.sm)
                        .font_weight(crate::theme::FONT_WEIGHT_MEDIUM)
                        .cursor_pointer()
                        .hover(|s| s.bg(palette.bg_hover).text_color(palette.text_primary))
                        .on_click(move |_, _, cx| {
                            store_action.update(cx, |s, cx| {
                                if let Some(cat) = &cat_opt {
                                    s.open_category(cat.clone(), cx);
                                } else {
                                    s.navigate(ViewType::Latest, cx);
                                }
                            });
                        })
                        .child(label)
                        .child(Icon::new(YeziIcon::ArrowRight).size(px(12.0)))
                        .reveal_on_focus()
                });

                Some(
                    v_flex()
                        .id(SharedString::from(format!("featured-shelf-{s_idx}")))
                        .w_full()
                        .mt(px(16.0))
                        .mb(px(24.0))
                        .child(
                            h_flex()
                                .w_full()
                                .mb(px(8.0))
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            Icon::new(icon)
                                                .size(px(16.0))
                                                .text_color(palette.text_primary),
                                        )
                                        .child(
                                            div()
                                                .text_color(palette.text_primary)
                                                .text_size(theme.typography.base)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .child(title),
                                        ),
                                )
                                .when_some(action_btn, |this, btn| this.child(btn)),
                        )
                        .when_some(subtitle, |this, sub| {
                            this.child(
                                div()
                                    .mt(px(-4.0))
                                    .mb(px(8.0))
                                    .text_color(palette.text_tertiary)
                                    .text_size(theme.typography.xs)
                                    .child(sub),
                            )
                        })
                        .child(
                            CardGrid::new(
                                SharedString::from(format!("featured-shelf-grid-{s_idx}")),
                                cards,
                                CardSize::Compact,
                            )
                            .fill_last_row(),
                        )
                        .into_any_element(),
                )
            })
            .collect();

        v_flex()
            .id("featured-view")
            .w_full()
            .when_some(off_banner, |this, banner| {
                this.child(div().mb(px(16.0)).child(banner))
            })
            .when_some(picker_card, |this, picker| {
                this.child(div().mb(px(20.0)).child(picker))
            })
            .when_some(skeleton_banner, |this, skel| {
                this.child(div().mb(px(16.0)).child(skel))
            })
            .when_some(error_card, |this, err| this.child(err))
            .when(has_any_hero, |this| {
                this.child(
                    v_flex()
                        .w_full()
                        .when_some(side_only_hero_header, |d, hdr| d.child(hdr))
                        .when_some(main_hero_el, |d, hero| {
                            d.child(div().mb(px(16.0)).child(hero))
                        })
                        .when_some(side_hero_grid, |d, grid| {
                            d.child(div().mb(px(24.0)).child(grid))
                        }),
                )
            })
            .children(shelf_elements)
            .when(!recent_rows.is_empty(), |this| {
                this.child(RecentStrip::new(recent_rows, store_for_recent))
            })
            .into_any_element()
    }
}
