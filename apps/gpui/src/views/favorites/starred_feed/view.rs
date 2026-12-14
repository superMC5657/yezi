//! `StarredFeed` 的渲染层。

use super::*;

impl Render for StarredFeed {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let oauth_login = self
            .app_store
            .read(cx)
            .library
            .active_login()
            .map(str::to_owned);
        if self.visible.is_none() {
            self.visible = Some(std::rc::Rc::new(self.filtered_rows(cx)));
        }
        let filtered_rows = self.visible.as_ref().unwrap().clone();
        let total_loaded = self.rows.len();
        let filtered_count = starred_footer_count(&filtered_rows);

        let favoritable_count = {
            let store = self.app_store.read(cx);
            favoritable_cataloged_ids(&filtered_rows, &store.library.favorite_ids).len()
        };
        let store_reset_plat = self.app_store.clone();
        let error_msg = self.error.clone();

        v_flex()
            .id("starred-feed-root")
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .mb(px(20.0))
                    .px(px(24.0))
                    .py(px(20.0))
                    .rounded(theme.radii.lg)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_card)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .flex_wrap()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(220.0))
                                    .gap(px(6.0))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(theme.typography.lg)
                                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                    .text_color(palette.text_primary)
                                                    .child(
                                                        t(locale, "favorites.sync_starred_title")
                                                            .to_string(),
                                                    ),
                                            )
                                            .when_some(oauth_login.clone(), |this, user| {
                                                this.child(
                                                    div()
                                                        .px(px(8.0))
                                                        .py(px(2.0))
                                                        .rounded(theme.radii.xs)
                                                        .bg(palette.brand_subtle)
                                                        .border_1()
                                                        .border_color(palette.border_nav_active)
                                                        .text_size(theme.typography.xs)
                                                        .font_weight(FONT_WEIGHT_MEDIUM)
                                                        .text_color(palette.brand_primary)
                                                        .child(t_args(
                                                            locale,
                                                            "favorites.logged_in_as",
                                                            &[("user", user.as_str())],
                                                        )),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme.typography.base)
                                            .text_color(palette.text_secondary)
                                            .child(
                                                t(locale, "favorites.sync_starred_desc")
                                                    .to_string(),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .w(px(220.0))
                                            .child(Input::new(&self.username_input).xsmall()),
                                    )
                                    .child(
                                        Button::new("starred-sync-btn")
                                            .primary()
                                            .xsmall()
                                            .compact()
                                            .disabled(self.loading)
                                            .icon(Icon::new(YeziIcon::RotateCcw).size(px(13.0)))
                                            .label(if self.loading {
                                                t(locale, "favorites.syncing")
                                            } else {
                                                t(locale, "favorites.sync_now")
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.handle_query(cx);
                                            })),
                                    ),
                            ),
                    )
                    .when_some(error_msg.clone(), |this, err| {
                        this.child(
                            div()
                                .mt(px(12.0))
                                .text_size(px(12.5))
                                .text_color(palette.status_danger)
                                .child(t_args(
                                    locale,
                                    "favorites.sync_error",
                                    &[("error", err.as_str())],
                                )),
                        )
                    }),
            )
            .child(if self.query_key.is_none() {
                EmptyState::new()
                    .title(t(locale, "favorites.not_synced_title"))
                    .icon(YeziIcon::Star)
                    .description(t(locale, "favorites.not_synced_desc"))
                    .into_any_element()
            } else if self.loading && total_loaded == 0 {
                div()
                    .w_full()
                    .py(px(32.0))
                    .text_center()
                    .text_size(theme.typography.base)
                    .text_color(palette.text_secondary)
                    .child(t(locale, "favorites.syncing").to_string())
                    .into_any_element()
            } else if total_loaded == 0 && !self.loading {
                if error_msg.is_some() {
                    div().into_any_element()
                } else {
                    div()
                        .w_full()
                        .mt(px(20.0))
                        .child(
                            EmptyState::new()
                                .description(t(locale, "favorites.starred_zero_desc")),
                        )
                        .into_any_element()
                }
            } else if filtered_count == 0 && total_loaded > 0 {
                FilterEmptyState::new(
                    "starred-filter-empty-reset",
                    t(locale, "favorites.starred_filter_empty_title").to_string(),
                    t(locale, "favorites.reset_device_filter").to_string(),
                    move |_, _, cx| {
                        store_reset_plat.update(cx, |s, cx| s.reset_platform_filter(cx));
                    },
                )
                .icon(YeziIcon::Star)
                .description(t(locale, "favorites.starred_filter_empty_desc").to_string())
                .into_any_element()
            } else {
                v_flex()
                    .w_full()
                    .child(
                        h_flex()
                            .w_full()
                            .mb(px(16.0))
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "favorites.starred_order_hint").to_string()),
                            )
                            .child(
                                Button::new("starred-favorite-cataloged")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .disabled(favoritable_count == 0)
                                    .icon(Icon::new(YeziIcon::BookmarkPlus).size(px(13.0)))
                                    .label(t(locale, "favorites.favorite_loaded_cataloged"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.favorite_loaded_cataloged(cx);
                                    })),
                            ),
                    )
                    .child(super::super::card_grid(
                        filtered_rows,
                        "starred-feed-grid",
                        self.app_store.clone(),
                        true,
                        cx,
                    ))
                    .child(if self.has_more {
                        let count_str = filtered_count.to_string();
                        v_flex()
                            .w_full()
                            .mt(px(4.0))
                            .mb(px(8.0))
                            .pt(px(12.0))
                            .px(px(16.0))
                            .pb(px(2.0))
                            .items_center()
                            .gap(px(4.0))
                            .rounded(theme.radii.sm)
                            .bg(palette.bg_hover)
                            .border_1()
                            .border_dashed()
                            .border_color(palette.border_default)
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .child(
                                        Icon::new(YeziIcon::ChevronsDown)
                                            .size(px(15.0))
                                            .text_color(palette.brand_primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme.typography.base)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .child(if self.loading_more {
                                                t(locale, "search.online_loading_more").to_string()
                                            } else {
                                                t(locale, "search.online_armed_more").to_string()
                                            }),
                                    )
                                    .child(
                                        Icon::new(YeziIcon::ChevronsDown)
                                            .size(px(15.0))
                                            .text_color(palette.brand_primary),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .child(t_args(
                                        locale,
                                        "search.online_armed_hint",
                                        &[("count", count_str.as_str())],
                                    )),
                            )
                            .child(
                                div().pt(px(8.0)).pb(px(12.0)).child(
                                    Button::new("starred-load-more")
                                        .secondary()
                                        .small()
                                        .h(theme.space(30.0))
                                        .disabled(self.loading_more)
                                        .label(if self.loading_more {
                                            t(locale, "featured.feed_loading")
                                        } else {
                                            t(locale, "favorites.starred_load_more")
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.handle_load_more(cx);
                                        })),
                                ),
                            )
                            .into_any_element()
                    } else if filtered_count > 0 {
                        div()
                            .w_full()
                            .pt(px(8.0))
                            .pb(px(28.0))
                            .text_center()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(t_args(
                                locale,
                                "favorites.starred_end",
                                &[("count", &filtered_count.to_string())],
                            ))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .into_any_element()
            })
    }
}
