//! 广场发现视图（`LaunchpadView`）：按需加载独立开发者的置顶推荐与最新上架清单，支持三档排序、乐观 Star/顶帖、深链高亮与讨论弹窗入口（ADR-0029 绝不写入主目录/亲和力）。

pub mod feed_state;
pub mod launchpad_card;
pub mod sort;

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, Anchor, AnyElement, App, Context, ElementId, Entity, FontWeight,
    IntoElement, Render, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{Icon, Sizable as _};
use yezi_core::launchpad::LaunchpadFeedResponse;

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, CountBadge, EmptyState, FeaturedCardGrid, FeaturedGridVariant, FilterEmptyState,
    FlyoutMenu, FlyoutMenuItem, SegmentedControl, SegmentedOption, StatusBanner,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::app_store::AppStore;
use crate::stores::navigation::{OpenModal, ViewFocus, ViewType};
use crate::stores::platform_filter::PlatformCounts;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};

use feed_state::LaunchpadFeedState;
use launchpad_card::{render_launchpad_card, LaunchpadCardHandlers, LaunchpadCardProps};
use sort::{current_epoch_ms, normalize_id, LaunchpadSortMode};

const SORT_MODES: &[LaunchpadSortMode] = &[
    LaunchpadSortMode::Recommended,
    LaunchpadSortMode::Latest,
    LaunchpadSortMode::Discussions,
];

fn sort_label_key(mode: LaunchpadSortMode) -> &'static str {
    match mode {
        LaunchpadSortMode::Recommended => "launchpad.sort.recommended",
        LaunchpadSortMode::Latest => "launchpad.sort.latest",
        LaunchpadSortMode::Discussions => "launchpad.sort.discussions",
    }
}

fn open_external_url(url: &str, cx: &App) {
    if let Some(global) = YeziGlobal::try_global(cx) {
        let _ = global.core.system().open_url(url);
    }
}

/// 广场视图组件。
pub struct LaunchpadView {
    app_store: Entity<AppStore>,
    state: LaunchpadFeedState,
    initial_load_started: bool,
    highlighted_id: Option<String>,
    focus_clear_seq: u64,
    last_reported_counts: Option<PlatformCounts>,
    _store_sub: Subscription,
}

impl LaunchpadView {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let store_for_release = app_store.clone();
        cx.on_release(move |_, cx| {
            if let Some(icon_store) = store_for_release.read(cx).icon_store() {
                icon_store.update(cx, |s, _| {
                    s.advance_launchpad_gate();
                });
            }
        })
        .detach();
        let store_sub = cx.observe(&app_store, |this, _, cx| {
            this.report_counts_if_needed(cx);
            cx.notify();
        });
        Self {
            app_store,
            state: LaunchpadFeedState::default(),
            initial_load_started: false,
            highlighted_id: None,
            focus_clear_seq: 0,
            last_reported_counts: None,
            _store_sub: store_sub,
        }
    }

    /// 供测试注入广场响应并校验排序、高亮与 ADR-0029 隔离约束。
    pub fn set_test_feed(&mut self, feed: LaunchpadFeedResponse, cx: &mut Context<Self>) {
        self.initial_load_started = true;
        let gen = self.state.begin_load(false);
        self.state.apply_feed_response(gen, feed);
        self.consume_focus_id_if_ready(cx);
        self.report_counts_if_needed(cx);
        cx.notify();
    }

    fn update_icon_gate(&self, gen: u64, cx: &mut Context<Self>) {
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            icon_store.update(cx, |s, _| {
                s.set_launchpad_gate(Some(gen));
            });
        }
    }

    fn advance_icon_gate(&self, cx: &mut App) {
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            icon_store.update(cx, |s, _| {
                s.advance_launchpad_gate();
            });
        }
    }

    fn load_feed(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        self.initial_load_started = true;
        let gen = self.state.begin_load(force_refresh);
        self.update_icon_gate(gen, cx);
        cx.notify();

        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            self.state.loading = false;
            self.state.refreshing = false;
            return;
        };
        spawn_core(
            cx,
            async move { core.launchpad().get_launchpad_feed(force_refresh).await },
            move |this, res, cx| {
                if gen != this.state.feed_gen {
                    return;
                }
                match res {
                    Ok(feed) => {
                        this.state.apply_feed_response(gen, feed);
                        this.consume_focus_id_if_ready(cx);
                        this.preheat_and_backfill(cx);
                        this.report_counts_if_needed(cx);
                        this.sync_discussions_pulse(gen, force_refresh, cx);
                    }
                    Err(err) => {
                        this.state.apply_feed_error(gen, err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn sync_discussions_pulse(&mut self, gen: u64, force_refresh: bool, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            return;
        };
        let captured_versions = self.state.capture_mutation_versions();
        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .sync_launchpad_discussions(force_refresh)
                    .await
            },
            move |this, res, cx| {
                if let Ok(pulses) = res {
                    if this
                        .state
                        .apply_pulse_items(gen, &pulses, &captured_versions)
                    {
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    fn preheat_and_backfill(&self, cx: &mut Context<Self>) {
        let dedup = self.state.deduplicated_summaries();
        if dedup.is_empty() {
            return;
        }
        // ADR-0029：绝不写入 full_catalog_apps / 亲和力，仅用于本页平台标签懒补齐与图标下载。
        self.app_store.update(cx, |s, cx| {
            s.lazy_backfill_platforms(&dedup, false, cx);
        });
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            let owned_pairs: Vec<(String, String)> = dedup
                .iter()
                .map(|app| (app.core.id.clone(), app.core.icon.clone()))
                .collect();
            icon_store.update(cx, |s, cx| {
                let refs: Vec<(&str, &str)> = owned_pairs
                    .iter()
                    .map(|(id, icon)| (id.as_str(), icon.as_str()))
                    .collect();
                s.queue_assembled_row_icons(&refs, cx);
            });
        }
    }

    fn consume_focus_id_if_ready(&mut self, cx: &mut Context<Self>) {
        if self.state.feed.is_none() {
            return;
        }
        let target = self
            .app_store
            .read(cx)
            .navigation
            .launchpad_focus_id
            .clone();
        let Some(focus_id) = target.filter(|s| !s.trim().is_empty()) else {
            return;
        };
        self.app_store.update(cx, |s, _| {
            s.navigation.launchpad_focus_id = None;
        });
        if !self.state.contains_entry(&focus_id) {
            return;
        }

        self.highlighted_id = Some(normalize_id(&focus_id));
        self.focus_clear_seq = self.focus_clear_seq.saturating_add(1);
        let seq = self.focus_clear_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |this, cx| {
                if this.focus_clear_seq == seq {
                    this.highlighted_id = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn require_login_or_proceed(&self, cx: &mut Context<Self>) -> bool {
        let logged_in = self.app_store.read(cx).library.oauth_user.is_some();
        if logged_in {
            return true;
        }
        let locale = self.app_store.read(cx).library.settings.language;
        let msg = t(locale, "launchpad.login_required");
        self.app_store.update(cx, |s, cx| {
            s.emit_toast(msg, NoticeTone::Warning, cx);
            s.navigate_with_focus(ViewType::Settings, Some(ViewFocus::SettingsAccount), cx);
        });
        false
    }

    fn handle_toggle_star(&mut self, app_id: &str, cx: &mut Context<Self>) {
        if !self.require_login_or_proceed(cx) {
            return;
        }
        let Some((prev_starred, prev_stars, ver)) = self.state.optimistic_toggle_star(app_id)
        else {
            return;
        };
        cx.notify();

        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            return;
        };
        let target_id = app_id.to_string();
        let target_async = target_id.clone();
        let locale = self.app_store.read(cx).library.settings.language;
        spawn_core(
            cx,
            async move {
                if prev_starred {
                    core.oauth()
                        .unstar_app(&target_async)
                        .await
                        .map(|_| None::<String>)
                } else {
                    core.oauth()
                        .star_app(&target_async)
                        .await
                        .map(|outcome| outcome.warning)
                }
            },
            move |this, res, cx| {
                match res {
                    Ok(Some(warning)) => {
                        this.app_store.update(cx, |s, cx| {
                            s.emit_toast(warning, NoticeTone::Warning, cx);
                        });
                    }
                    Ok(None) => {}
                    Err(err) => {
                        this.state
                            .rollback_star(&target_id, ver, prev_starred, prev_stars);
                        let msg = t_args(
                            locale,
                            "launchpad.star_failed",
                            &[("error", &err.to_string())],
                        );
                        this.app_store.update(cx, |s, cx| {
                            s.emit_toast(msg, NoticeTone::Error, cx);
                        });
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn handle_toggle_upvote(&mut self, app_id: &str, cx: &mut Context<Self>) {
        if !self.require_login_or_proceed(cx) {
            return;
        }
        let Some(entry_meta) = self.state.feed.as_ref().and_then(|feed| {
            let key = normalize_id(app_id);
            feed.spotlight
                .iter()
                .chain(feed.items.iter())
                .find(|e| normalize_id(&e.summary.core.id) == key)
                .map(|e| {
                    (
                        e.discussion_repo.clone(),
                        e.discussion_number,
                        e.discussion_node_id.clone(),
                    )
                })
        }) else {
            return;
        };
        let Some((prev_upvoted, prev_upvotes, ver)) = self.state.optimistic_toggle_upvote(app_id)
        else {
            return;
        };
        cx.notify();

        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            return;
        };
        let target_id = app_id.to_string();
        let (repo, number, node_id) = entry_meta;
        let locale = self.app_store.read(cx).library.settings.language;
        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_upvote(&repo, number, node_id.as_deref(), prev_upvoted)
                    .await
            },
            move |this, res, cx| {
                match res {
                    Ok(result) => {
                        this.state.commit_upvote_result(
                            &target_id,
                            ver,
                            result.viewer_has_upvoted,
                            result.upvote_count,
                        );
                    }
                    Err(err) => {
                        this.state
                            .rollback_upvote(&target_id, ver, prev_upvoted, prev_upvotes);
                        let msg = t_args(
                            locale,
                            "launchpad.upvote_failed",
                            &[("error", &err.to_string())],
                        );
                        this.app_store.update(cx, |s, cx| {
                            s.emit_toast(msg, NoticeTone::Error, cx);
                        });
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn report_counts_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.app_store.read(cx).current_view() != ViewType::Launchpad {
            return;
        }
        let (selected, resolved) = {
            let store = self.app_store.read(cx);
            (
                store.platform_filter.selected_platforms.clone(),
                store.platform_filter.resolved_other_ids.clone(),
            )
        };
        let (_, _, counts, _) =
            self.state
                .partitioned_views(&selected, &resolved, current_epoch_ms());
        if self.last_reported_counts.as_ref() == Some(&counts) {
            return;
        }
        self.last_reported_counts = Some(counts);
        self.app_store.update(cx, |s, cx| {
            s.report_view_platform_counts(ViewType::Launchpad, Some(counts), cx);
        });
    }

    fn ensure_active_load(&mut self, cx: &mut Context<Self>) {
        let is_active = self.app_store.read(cx).current_view() == ViewType::Launchpad;
        if !is_active {
            if self.last_reported_counts.is_some() {
                self.last_reported_counts = None;
                self.advance_icon_gate(cx);
            }
            return;
        }
        if !self.initial_load_started {
            self.load_feed(false, cx);
        } else {
            self.consume_focus_id_if_ready(cx);
            self.report_counts_if_needed(cx);
        }
    }

    fn render_submit_menu(&self, locale: Locale, _cx: &mut Context<Self>) -> impl IntoElement {
        let issue_url = self
            .state
            .feed
            .as_ref()
            .map(|f| f.submit_issue_url.clone())
            .filter(|s| !s.trim().is_empty());
        let web_url = self
            .state
            .feed
            .as_ref()
            .map(|f| f.submit_web_url.clone())
            .filter(|s| !s.trim().is_empty());

        let store_wizard = self.app_store.clone();
        let mut items =
            vec![
                FlyoutMenuItem::action(t(locale, "launchpad.submit_wizard"), move |_, _, cx| {
                    store_wizard.update(cx, |s, cx| {
                        s.open_modal(OpenModal::LaunchpadSubmit, cx);
                    });
                })
                .icon(YeziIcon::Rocket),
            ];
        if let Some(url) = issue_url {
            items.push(
                FlyoutMenuItem::action(t(locale, "launchpad.submit_issue"), move |_, _, cx| {
                    open_external_url(&url, cx);
                })
                .icon(YeziIcon::ExternalLink),
            );
        }
        if let Some(url) = web_url {
            items.push(
                FlyoutMenuItem::action(t(locale, "launchpad.submit_web"), move |_, _, cx| {
                    open_external_url(&url, cx);
                })
                .icon(YeziIcon::Globe),
            );
        }

        let trigger = Button::new("launchpad-submit-trigger")
            .primary()
            .small()
            .icon(Icon::new(YeziIcon::Megaphone).size(px(13.5)))
            .label(t(locale, "launchpad.submit"));

        FlyoutMenu::new(trigger)
            .anchor(Anchor::TopRight)
            .min_width(px(210.0))
            .items(items)
    }

    fn render_skeleton_cards(&self, cx: &App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let card_bg = theme.palette.bg_card;
        let border_subtle = theme.palette.border_subtle;
        let radius_lg = theme.radii.lg;
        let items: Vec<AnyElement> = (0..4)
            .map(|idx| {
                div()
                    .id(ElementId::Name(format!("launchpad-skeleton-{idx}").into()))
                    .w_full()
                    .p(px(16.0))
                    .rounded(radius_lg)
                    .border_1()
                    .border_color(border_subtle)
                    .bg(card_bg)
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(skeleton_box(px(44.0).into(), px(44.0).into(), cx))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(skeleton_box(px(160.0).into(), px(14.0).into(), cx))
                                    .child(skeleton_box(px(110.0).into(), px(11.0).into(), cx)),
                            ),
                    )
                    .child(skeleton_box(px(260.0).into(), px(13.0).into(), cx))
                    .into_any_element()
            })
            .collect();
        FeaturedCardGrid::new("launchpad-skeleton-grid", items)
            .variant(FeaturedGridVariant::Standard)
    }
}

impl Render for LaunchpadView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_active_load(cx);

        let locale = self.app_store.read(cx).library.settings.language;
        let submit_menu = self.render_submit_menu(locale, cx);

        let (selected_platforms, resolved_other_ids) = {
            let store = self.app_store.read(cx);
            (
                store.platform_filter.selected_platforms.clone(),
                store.platform_filter.resolved_other_ids.clone(),
            )
        };
        let now_ms = current_epoch_ms();
        let (spotlight, recent_items, _, total_unfiltered) =
            self.state
                .partitioned_views(&selected_platforms, &resolved_other_ids, now_ms);

        let entity_star = cx.entity().clone();
        let entity_upvote = cx.entity().clone();
        let handlers = LaunchpadCardHandlers {
            on_toggle_star: Rc::new(move |id, cx| {
                let id_owned = id.to_string();
                entity_star.update(cx, |this, cx| {
                    this.handle_toggle_star(&id_owned, cx);
                });
            }),
            on_toggle_upvote: Rc::new(move |id, cx| {
                let id_owned = id.to_string();
                entity_upvote.update(cx, |this, cx| {
                    this.handle_toggle_upvote(&id_owned, cx);
                });
            }),
            preview_disabled: false,
        };

        let show_recent_count = !self.state.loading && self.state.error.is_none();

        let sort_options: Vec<SegmentedOption<LaunchpadSortMode>> = SORT_MODES
            .iter()
            .map(|m| SegmentedOption::new(*m, t(locale, sort_label_key(*m))))
            .collect();
        let sort_tabs = SegmentedControl::new(
            "launchpad-sort-tabs",
            self.state.sort_mode,
            sort_options,
            cx.listener(|this, mode: &LaunchpadSortMode, _, cx| {
                if this.state.sort_mode != *mode {
                    this.state.sort_mode = *mode;
                    cx.notify();
                }
            }),
        );

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let header = div()
            .w_full()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(16.0))
            .flex_wrap()
            .child(
                div()
                    .flex_1()
                    .min_w(px(240.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::Rocket)
                                    .size(px(20.0))
                                    .text_color(palette.brand_primary),
                            )
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "launchpad.title")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(palette.text_tertiary)
                            .child(t(locale, "launchpad.subtitle")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("launchpad-refresh-btn")
                            .outline()
                            .small()
                            .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.5)))
                            .label(t(locale, "launchpad.refresh"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.load_feed(true, cx);
                            })),
                    )
                    .child(submit_menu),
            );

        let is_stale = self.state.feed.as_ref().is_some_and(|f| f.is_stale);
        let stale_banner = is_stale.then(|| {
            StatusBanner::new(NoticeTone::Warning, t(locale, "launchpad.stale_notice"))
                .icon(YeziIcon::WifiOff)
        });

        let error_banner = self.state.error.as_ref().map(|err_msg| {
            StatusBanner::new(
                NoticeTone::Error,
                format!("{} — {err_msg}", t(locale, "launchpad.error_title")),
            )
            .action(
                Button::new("launchpad-error-retry")
                    .secondary()
                    .xsmall()
                    .compact()
                    .label(t(locale, "launchpad.retry"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.load_feed(true, cx);
                    })),
            )
        });

        let body = if self.state.loading && self.state.feed.is_none() {
            self.render_skeleton_cards(cx).into_any_element()
        } else if self.state.feed.is_none() && self.state.error.is_some() {
            EmptyState::new()
                .icon(YeziIcon::Rocket)
                .title(t(locale, "launchpad.error_title"))
                .description(t(locale, "launchpad.error_desc"))
                .action(
                    Button::new("launchpad-empty-retry")
                        .secondary()
                        .small()
                        .label(t(locale, "launchpad.retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.load_feed(true, cx);
                        })),
                )
                .into_any_element()
        } else if total_unfiltered == 0 {
            EmptyState::new()
                .icon(YeziIcon::Rocket)
                .title(t(locale, "launchpad.empty_title"))
                .description(t(locale, "launchpad.empty_desc"))
                .into_any_element()
        } else if spotlight.is_empty() && recent_items.is_empty() {
            FilterEmptyState::new(
                t(locale, "launchpad.filter_empty_title"),
                t(locale, "launchpad.filter_empty_desc"),
                t(locale, "launchpad.reset_device_filter"),
                cx.listener(|this, _, _, cx| {
                    this.app_store.update(cx, |s, cx| {
                        s.reset_platform_filter(cx);
                    });
                }),
            )
            .into_any_element()
        } else {
            let store_ref = &self.app_store;
            let spotlight_cards: Vec<AnyElement> = spotlight
                .iter()
                .map(|entry| {
                    let focused = self
                        .highlighted_id
                        .as_deref()
                        .is_some_and(|h| h == normalize_id(&entry.summary.core.id));
                    render_launchpad_card(
                        LaunchpadCardProps {
                            entry,
                            section: "spotlight",
                            focused,
                            now_ms,
                            locale,
                        },
                        store_ref,
                        &handlers,
                        cx,
                    )
                })
                .collect();

            let recent_cards: Vec<AnyElement> = recent_items
                .iter()
                .map(|entry| {
                    let focused = self
                        .highlighted_id
                        .as_deref()
                        .is_some_and(|h| h == normalize_id(&entry.summary.core.id));
                    render_launchpad_card(
                        LaunchpadCardProps {
                            entry,
                            section: "recent",
                            focused,
                            now_ms,
                            locale,
                        },
                        store_ref,
                        &handlers,
                        cx,
                    )
                })
                .collect();

            let text_tertiary = palette.text_tertiary;
            let text_primary = palette.text_primary;

            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .when(!spotlight_cards.is_empty(), |this| {
                    let count = spotlight_cards.len();
                    this.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Icon::new(YeziIcon::Pin)
                                            .size(px(15.0))
                                            .text_color(text_tertiary),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .text_color(text_primary)
                                            .child(t(locale, "launchpad.spotlight_title")),
                                    )
                                    .child(CountBadge::new(count)),
                            )
                            .child(
                                FeaturedCardGrid::new("launchpad-spotlight-grid", spotlight_cards)
                                    .variant(FeaturedGridVariant::Standard),
                            ),
                    )
                })
                .when(!recent_cards.is_empty(), |this| {
                    let count = recent_cards.len();
                    this.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(15.0))
                                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                    .text_color(text_primary)
                                                    .child(t(locale, "launchpad.recent_title")),
                                            )
                                            .when(show_recent_count, |this| {
                                                this.child(CountBadge::new(count))
                                            }),
                                    )
                                    .child(sort_tabs),
                            )
                            .child(
                                FeaturedCardGrid::new("launchpad-recent-grid", recent_cards)
                                    .variant(FeaturedGridVariant::Standard),
                            ),
                    )
                })
                .into_any_element()
        };

        div()
            .id("launchpad-view-root")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(header)
            .when_some(stale_banner, |this, b| this.child(b))
            .when_some(error_banner, |this, b| this.child(b))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use yezi_core::launchpad::{LaunchpadEntry, LaunchpadMaker};
    use yezi_core::models::{AppCore, AppSummary};

    fn make_entry(id: &str, pinned: bool, platforms: &[&str]) -> LaunchpadEntry {
        let mut parts = id.split('/');
        let s = AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: id.to_string(),
                description_en: None,
                owner: parts.next().unwrap_or("alice").to_string(),
                repo: parts.next().unwrap_or("tool").to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: String::new(),
                stars: 25,
                forks: 0,
                license: String::new(),
                latest_version: String::new(),
                category: String::new(),
                category_name: String::new(),
                is_verified: false,
                forge: None,
                forge_host: None,
                homepage: None,
                platforms: platforms.iter().map(|p| (*p).to_string()).collect(),
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                alternatives: Vec::new(),
            },
        };
        LaunchpadEntry {
            summary: s,
            maker_note: "自荐一句话".to_string(),
            maker_note_en: Some("One-liner".to_string()),
            maker: LaunchpadMaker {
                login: "alice".to_string(),
                name: Some("Alice".to_string()),
                avatar_url: String::new(),
                html_url: "https://github.com/alice".to_string(),
            },
            launched_at: "2026-04-09T00:00:00Z".to_string(),
            latest_release_at: None,
            stars_7d_delta: 8,
            discussion_repo: "yezi/discussions".to_string(),
            discussion_number: 5,
            discussion_node_id: None,
            discussion_url: String::new(),
            discussion_comments_count: 3,
            discussion_upvotes: 7,
            is_pinned: pinned,
            pin_until: None,
            pin_tier: None,
            viewer_has_starred: false,
            viewer_has_upvoted: false,
        }
    }

    #[gpui::test]
    fn launchpad_view_never_writes_to_catalog_and_redirects_logged_out_star(
        cx: &mut gpui::TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            AppStore::init(cx)
        });
        let before_catalog_len = store.read_with(cx, |s, _| s.catalog.full_catalog_apps.len());

        store.update(cx, |s, cx| {
            s.open_launchpad_item("alice/tool-one", cx);
        });
        assert_eq!(
            store.read_with(cx, |s, _| s.current_view()),
            ViewType::Launchpad
        );

        let view = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
        view.update(cx, |v, cx| {
            v.set_test_feed(
                LaunchpadFeedResponse {
                    spotlight: vec![make_entry("alice/tool-spotlight", true, &["windows"])],
                    items: vec![make_entry("alice/tool-one", false, &["macos"])],
                    discussions_repo: "yezi/discussions".to_string(),
                    submit_issue_url: "https://github.com/issues/new".to_string(),
                    submit_web_url: "https://yezi.dev/submit".to_string(),
                    generated_at: None,
                    cached_at: None,
                    is_stale: true,
                },
                cx,
            );
        });
        cx.run_until_parked();

        let after_catalog_len = store.read_with(cx, |s, _| s.catalog.full_catalog_apps.len());
        assert_eq!(before_catalog_len, after_catalog_len);

        assert_eq!(
            store.read_with(cx, |s, _| s.navigation.launchpad_focus_id.clone()),
            None
        );
        view.read_with(cx, |v, _| {
            assert_eq!(v.highlighted_id.as_deref(), Some("alice/tool-one"));
        });

        view.update(cx, |v, cx| {
            v.handle_toggle_star("alice/tool-one", cx);
        });
        assert_eq!(
            store.read_with(cx, |s, _| s.current_view()),
            ViewType::Settings
        );
        assert_eq!(
            store.read_with(cx, |s, _| s.navigation.view_focus),
            Some(ViewFocus::SettingsAccount)
        );
        view.read_with(cx, |v, _| {
            assert!(!v.state.feed.as_ref().unwrap().items[0].viewer_has_starred);
        });
    }
}
