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
            .oauth_user
            .as_ref()
            .map(|u| u.login.clone());
        let filtered_rows = self.filtered_rows(cx);
        let total_loaded = self.rows.len();
        let filtered_count = starred_footer_count(&filtered_rows);

        let favoritable_count = {
            let store = self.app_store.read(cx);
            favoritable_cataloged_ids(&filtered_rows, &store.library.favorite_ids).len()
        };
        let cards: Vec<AnyElement> = filtered_rows
            .iter()
            .enumerate()
            .map(|(ix, app)| {
                let store_move = self.app_store.clone();
                AppCard::new(
                    SharedString::from(format!("starred-card-{ix}-{}", app.core.id)),
                    app.clone(),
                )
                .variant(AppCardVariant::FeaturedCard)
                .bind_app_store(self.app_store.clone(), cx)
                .on_move_in(move |summary, _, cx| {
                    store_move.update(cx, |s, cx| s.move_in_to_draft(summary.clone(), cx));
                })
                .into_any_element()
            })
            .collect();

        let store_login_nav = self.app_store.clone();
        let store_reset_plat = self.app_store.clone();

        v_flex()
            .id("starred-feed-root")
            .w_full()
            .gap(px(14.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .p(px(14.0))
                    .rounded(theme.radii.lg)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_card)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(220.0))
                            .gap(px(4.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Icon::new(YeziIcon::Star)
                                            .size(px(15.0))
                                            .text_color(palette.text_primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme.typography.base)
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
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_tertiary)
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
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "favorites.sync_starred_desc").to_string()),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(px(200.0))
                                    .child(Input::new(&self.username_input).xsmall()),
                            )
                            .child(
                                Button::new("starred-sync-btn")
                                    .primary()
                                    .xsmall()
                                    .compact()
                                    .disabled(self.loading)
                                    .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.0)))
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
            .when_some(self.error.clone(), |this, err| {
                this.child(StatusBanner::new(
                    NoticeTone::Error,
                    t_args(locale, "favorites.sync_error", &[("error", err.as_str())]),
                ))
            })
            .child(if self.query_key.is_none() {
                let mut empty = EmptyState::new()
                    .title(t(locale, "favorites.not_synced_title"))
                    .icon(YeziIcon::Star)
                    .description(t(locale, "favorites.not_synced_desc"));
                if oauth_login.is_none() {
                    empty = empty.action(
                        Button::new("starred-go-login")
                            .secondary()
                            .small()
                            .icon(Icon::new(YeziIcon::LogIn).size(px(13.0)))
                            .label(t(locale, "launchpad.go_login"))
                            .on_click(move |_, _, cx| {
                                store_login_nav.update(cx, |s, cx| {
                                    s.navigate_with_focus(
                                        ViewType::Settings,
                                        Some(ViewFocus::SettingsAccount),
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                empty.into_any_element()
            } else if total_loaded == 0 && !self.loading {
                EmptyState::new()
                    .title(t(locale, "favorites.sync_starred_title"))
                    .icon(YeziIcon::Star)
                    .description(t(locale, "favorites.starred_zero_desc"))
                    .into_any_element()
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
                    .gap(px(14.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .child(t(locale, "favorites.starred_order_hint").to_string()),
                            )
                            .child(
                                Button::new("starred-favorite-cataloged")
                                    .secondary()
                                    .xsmall()
                                    .compact()
                                    .disabled(favoritable_count == 0)
                                    .icon(Icon::new(YeziIcon::Star).size(px(13.0)))
                                    .label(t(locale, "favorites.favorite_loaded_cataloged"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.favorite_loaded_cataloged(cx);
                                    })),
                            ),
                    )
                    .child(FeaturedCardGrid::new("starred-feed-grid", cards))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_center()
                            .py(px(8.0))
                            .child(if self.has_more {
                                Button::new("starred-load-more")
                                    .secondary()
                                    .small()
                                    .disabled(self.loading_more)
                                    .icon(Icon::new(YeziIcon::ChevronsDown).size(px(13.0)))
                                    .label(if self.loading_more {
                                        t(locale, "favorites.syncing")
                                    } else {
                                        t(locale, "favorites.starred_load_more")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_load_more(cx);
                                    }))
                                    .into_any_element()
                            } else {
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_tertiary)
                                    .child(t_args(
                                        locale,
                                        "favorites.starred_end",
                                        &[("count", &filtered_count.to_string())],
                                    ))
                                    .into_any_element()
                            }),
                    )
                    .into_any_element()
            })
    }
}
