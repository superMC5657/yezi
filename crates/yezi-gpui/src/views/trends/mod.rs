//! 趋势榜单视图（`TrendsView`）：6 榜分段切换、SWR 会话与异步充实、离线/分类错误横幅与平台过滤。

pub mod trend_card;
pub mod trend_session;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, Anchor, App, Context, ElementId, Entity, FontWeight, IntoElement,
    ListSizingBehavior, Render, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{Icon, Sizable as _};
use yezi_core::db::custom_apps::OFFICIAL_CATEGORIES;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::IconLane;
use yezi_core::models::AppSummary;
use yezi_core::trends::models::{TrendBoardId, TrendBoardResponse, TrendErrorKind};

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, AppRowList, CountBadge, EmptyState, FilterEmptyState, FlyoutMenu, FlyoutMenuItem,
    SegmentedControl, SegmentedOption, StatusBanner,
};
use crate::i18n::{t, Locale};
use crate::stores::app_store::{AppStore, PlatformBackfillOutcome};
use crate::stores::build_catalog_id_set;
use crate::stores::icon_store::{is_local_image_path, is_remote_http_url, AdmitIconHitArgs};
use crate::stores::navigation::ViewType;
use crate::stores::platform_filter::PlatformCounts;
use crate::theme::{NoticeTone, YeziTheme};
use crate::views::featured::category_name;

use trend_card::build_trend_card;
use trend_session::{
    classify_trend_error, parse_trend_opts, partition_trend_display, serialize_trend_opts,
    DisplayTrendItem, TrendSessionState, ALL_TREND_BOARDS, TRENDS_PREFS_KEY,
};

const TREND_LANGUAGES: &[&str] = &[
    "rust",
    "typescript",
    "python",
    "go",
    "swift",
    "c++",
    "kotlin",
    "zig",
];

fn board_title_key(board: TrendBoardId) -> &'static str {
    match board {
        TrendBoardId::Daily => "trends.board_daily",
        TrendBoardId::Weekly => "trends.board_weekly",
        TrendBoardId::Monthly => "trends.board_monthly",
        TrendBoardId::New => "trends.board_new",
        TrendBoardId::Rising => "trends.board_rising",
        TrendBoardId::Healthy => "trends.board_healthy",
    }
}

fn board_desc_key(board: TrendBoardId) -> &'static str {
    match board {
        TrendBoardId::Daily => "trends.board_daily_desc",
        TrendBoardId::Weekly => "trends.board_weekly_desc",
        TrendBoardId::Monthly => "trends.board_monthly_desc",
        TrendBoardId::New => "trends.board_new_desc",
        TrendBoardId::Rising => "trends.board_rising_desc",
        TrendBoardId::Healthy => "trends.board_healthy_desc",
    }
}

fn error_desc_key(kind: TrendErrorKind) -> &'static str {
    match kind {
        TrendErrorKind::Network => "trends.error_network",
        TrendErrorKind::Timeout => "trends.error_timeout",
        TrendErrorKind::RateLimited => "trends.error_rate_limited",
        TrendErrorKind::Unavailable => "trends.error_unavailable",
    }
}

/// 为榜单行预热 `IconStore`：已落盘本地图标直接收编，远端 URL 批量入队，空图标跳过。
pub(crate) fn queue_summary_icons(
    app_store: &Entity<AppStore>,
    summaries: &[AppSummary],
    cx: &mut App,
) {
    let Some(icon_store) = app_store.read(cx).icon_store() else {
        return;
    };
    let items: Vec<(String, String)> = summaries
        .iter()
        .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
        .filter(|(_, icon)| !icon.is_empty())
        .collect();
    if items.is_empty() {
        return;
    }
    icon_store.update(cx, |ic, cx| {
        let mut remote: Vec<(&str, &str)> = Vec::new();
        for (id, icon) in &items {
            if is_remote_http_url(icon) {
                remote.push((id.as_str(), icon.as_str()));
            } else if is_local_image_path(Path::new(icon)) {
                ic.admit_icon_hit(
                    AdmitIconHitArgs::local(id.as_str(), PathBuf::from(icon)),
                    cx,
                );
            }
        }
        if !remote.is_empty() {
            ic.queue_assembled_row_icons(&remote, cx);
        }
    });
}

/// 趋势榜视图组件。
pub struct TrendsView {
    app_store: Entity<AppStore>,
    session: TrendSessionState,
    initial_load_started: bool,
    last_reported_counts: Option<PlatformCounts>,
    /// 上一次观测到的路由活跃态，用于离页时推进图标水位并清空侧栏计数槽。
    was_active: bool,
    _subscriptions: Vec<Subscription>,
}

impl TrendsView {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let mut session = TrendSessionState::default();
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Ok(raw) = global.core.settings().ui_prefs_get(TRENDS_PREFS_KEY) {
                session.opts = parse_trend_opts(raw.as_deref());
            }
        }
        let store_for_release = app_store.clone();
        cx.on_release(move |_, cx| {
            if let Some(icon_store) = store_for_release.read(cx).icon_store() {
                icon_store.update(cx, |s, _| {
                    s.advance_trend_gate();
                });
            }
        })
        .detach();
        let store_sub = cx.observe(&app_store, |this, _, cx| {
            this.sync_route(cx);
            this.report_counts_if_needed(cx);
            cx.notify();
        });
        let was_active = app_store.read(cx).current_view() == ViewType::Trends;
        Self {
            app_store,
            session,
            initial_load_started: false,
            last_reported_counts: None,
            was_active,
            _subscriptions: vec![store_sub],
        }
    }

    /// 离页时推进趋势图标水位（丢弃在途补图）并清空侧栏计数槽；在 store 观察回调中执行，
    /// 不依赖本视图离屏后不再触发的 `render`。
    fn sync_route(&mut self, cx: &mut Context<Self>) {
        let active = self.app_store.read(cx).current_view() == ViewType::Trends;
        if self.was_active && !active {
            self.last_reported_counts = None;
            self.advance_icon_gate(cx);
        }
        self.was_active = active;
    }

    /// 供测试或外部显式注入榜单会话（如测试 `stale` / `error_kind` / 排序渲染）。
    pub fn set_test_response(&mut self, response: TrendBoardResponse, cx: &mut Context<Self>) {
        self.initial_load_started = true;
        let (gen, key) = self.session.begin_fetch(false);
        self.session.apply_board_response(gen, &key, response);
        self.report_counts_if_needed(cx);
        cx.notify();
    }

    fn persist_opts(&self, cx: &App) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        if let Some(json) = serialize_trend_opts(&self.session.opts) {
            if let Err(err) = global.core.settings().ui_prefs_set(TRENDS_PREFS_KEY, &json) {
                log::warn!(target: "trends", "failed to persist ui.trends.opts: {err}");
            }
        }
    }

    fn set_board(&mut self, board: TrendBoardId, cx: &mut Context<Self>) {
        if self.session.opts.board == board {
            return;
        }
        self.session.opts.board = board;
        self.persist_opts(cx);
        self.fetch_board(false, cx);
    }

    fn set_language(&mut self, language: Option<String>, cx: &mut Context<Self>) {
        if self.session.opts.language == language {
            return;
        }
        self.session.opts.language = language;
        self.persist_opts(cx);
        self.fetch_board(false, cx);
    }

    fn set_category(&mut self, category: Option<String>, cx: &mut Context<Self>) {
        if self.session.opts.category == category {
            return;
        }
        self.session.opts.category = category;
        self.persist_opts(cx);
        self.fetch_board(false, cx);
    }

    /// 新一轮请求：推进水位丢弃上一轮在途补图，并在 core 分配 `IconLane::Trend` 世代前放开期望世代。
    fn begin_icon_gate(&self, cx: &mut Context<Self>) {
        let Some(icon_store) = self.app_store.read(cx).icon_store() else {
            return;
        };
        let board_id = self.session.opts.board.as_str().to_string();
        icon_store.update(cx, |s, _| {
            s.advance_trend_gate();
            s.set_trend_gate(Some(board_id), None);
        });
    }

    /// 绑定 core `enrich_trend_repos` 实际推进的 `IconLane::Trend` 世代（流式补图事件携带该世代）。
    fn pin_icon_gate(&self, lane_gen: u64, cx: &mut Context<Self>) {
        let Some(icon_store) = self.app_store.read(cx).icon_store() else {
            return;
        };
        let board_id = self.session.opts.board.as_str().to_string();
        icon_store.update(cx, |s, _| {
            s.set_trend_gate(Some(board_id), Some(lane_gen));
        });
    }

    fn advance_icon_gate(&self, cx: &mut App) {
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            icon_store.update(cx, |s, _| {
                s.advance_trend_gate();
            });
        }
    }

    fn matching_base(&self, cx: &App) -> Vec<AppSummary> {
        let store = self.app_store.read(cx);
        let mut base = Vec::with_capacity(
            store.catalog.full_catalog_apps.len() + store.catalog.local_library_summaries.len(),
        );
        base.extend(store.catalog.full_catalog_apps.iter().cloned());
        base.extend(store.catalog.local_library_summaries.iter().cloned());
        base
    }

    fn fetch_board(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        self.initial_load_started = true;
        let (gen, cache_key) = self.session.begin_fetch(force_refresh);
        self.begin_icon_gate(cx);

        let board = self.session.opts.board;
        let language = self.session.opts.language.clone();
        let category = self.session.opts.category.clone();

        if !self.session.repos.is_empty() {
            self.hydrating_from_caches(gen, cx);
        }
        self.report_counts_if_needed(cx);
        cx.notify();

        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            self.session.loading = false;
            self.session.refreshing = false;
            return;
        };
        spawn_core(
            cx,
            async move {
                core.trends()
                    .get_trend_board(
                        board,
                        language.as_deref(),
                        category.as_deref(),
                        force_refresh,
                    )
                    .await
            },
            move |this, res, cx| {
                if gen != this.session.board_gen {
                    return;
                }
                match res {
                    Ok(resp) => {
                        if this.session.apply_board_response(gen, &cache_key, resp) {
                            this.hydrating_from_caches(gen, cx);
                            this.start_batch_and_online_enrich(gen, force_refresh, cx);
                            this.report_counts_if_needed(cx);
                        }
                    }
                    Err(err) => {
                        let kind = classify_trend_error(&err.to_string());
                        this.session.apply_board_error(gen, kind);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn hydrating_from_caches(&mut self, gen: u64, cx: &mut Context<Self>) {
        if gen != self.session.board_gen {
            return;
        }
        let matching_base = self.matching_base(cx);
        let mut cache_snapshot = self.app_store.read(cx).enrich_cache.clone();
        let _ = self
            .session
            .collect_uncached_ids(&mut cache_snapshot, &matching_base);
    }

    fn start_batch_and_online_enrich(
        &mut self,
        gen: u64,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(core_batch) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core))
        else {
            return;
        };
        let matching_base = self.matching_base(cx);
        let mut cache_snapshot = self.app_store.read(cx).enrich_cache.clone();
        let uncached_ids = self
            .session
            .collect_uncached_ids(&mut cache_snapshot, &matching_base);
        let requests = self.session.build_enrich_requests(&matching_base);

        if uncached_ids.is_empty() && requests.is_empty() {
            self.schedule_backfill_and_icons(cx);
            return;
        }

        self.session.enriching = !requests.is_empty();
        if !uncached_ids.is_empty() {
            spawn_core(
                cx,
                async move { core_batch.detail().get_repo_cards_batch(uncached_ids).await },
                move |this, res, cx| {
                    if gen != this.session.board_gen {
                        return;
                    }
                    if let Ok(cards) = res {
                        let mut hydrated = Vec::new();
                        for card in cards.into_iter().flatten() {
                            hydrated.push((card.summary, card.confirmed_other));
                        }
                        if !hydrated.is_empty() {
                            this.apply_enrich_batch(gen, hydrated, cx);
                        }
                    }
                    this.start_online_enrich(gen, force_refresh, cx);
                },
            )
            .detach();
        } else {
            self.start_online_enrich(gen, force_refresh, cx);
        }
    }

    fn start_online_enrich(&mut self, gen: u64, force_refresh: bool, cx: &mut Context<Self>) {
        if gen != self.session.board_gen {
            return;
        }
        let matching_base = self.matching_base(cx);
        let requests = self.session.build_enrich_requests(&matching_base);
        if requests.is_empty() {
            self.session.enriching = false;
            self.schedule_backfill_and_icons(cx);
            cx.notify();
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            self.session.enriching = false;
            return;
        };
        let board = Some(self.session.opts.board);
        self.session.enriching = true;
        spawn_core(
            cx,
            async move {
                let res = core
                    .catalog()
                    .enrich_trend_repos(requests, board, force_refresh)
                    .await;
                (res, IconLane::Trend.current())
            },
            move |this, (res, lane_gen), cx| {
                if gen != this.session.board_gen {
                    return;
                }
                this.pin_icon_gate(lane_gen, cx);
                this.session.enriching = false;
                if let Ok(results) = res {
                    let enriched: Vec<(AppSummary, bool)> = results
                        .into_iter()
                        .flatten()
                        .map(|app| (app, false))
                        .collect();
                    if !enriched.is_empty() {
                        this.apply_enrich_batch(gen, enriched, cx);
                    }
                }
                this.schedule_backfill_and_icons(cx);
                this.report_counts_if_needed(cx);
                cx.notify();
            },
        )
        .detach();
    }

    fn apply_enrich_batch(
        &mut self,
        gen: u64,
        entries: Vec<(AppSummary, bool)>,
        cx: &mut Context<Self>,
    ) {
        let mut cache_clone = self.app_store.read(cx).enrich_cache.clone();
        if self
            .session
            .apply_enriched_summaries(gen, entries.clone(), &mut cache_clone)
        {
            self.app_store.update(cx, |s, _| {
                s.enrich_cache = cache_clone;
                for (app, confirmed) in &entries {
                    if *confirmed {
                        s.platform_filter
                            .confirm_other_ids(std::slice::from_ref(&app.core.id));
                    }
                }
            });
            self.report_counts_if_needed(cx);
        }
    }

    fn schedule_backfill_and_icons(&self, cx: &mut Context<Self>) {
        let matching_base = self.matching_base(cx);
        let items = self.session.build_display_items(&matching_base);
        let summaries: Vec<AppSummary> = items
            .iter()
            .filter_map(|row| row.best_summary().cloned())
            .collect();
        if summaries.is_empty() {
            return;
        }
        let weak_view = cx.entity().downgrade();
        let gen = self.session.board_gen;
        self.app_store.update(cx, |s, cx| {
            s.lazy_backfill_platforms_then(&summaries, false, cx, move |_, outcome, cx| {
                let outcome = outcome.clone();
                cx.defer(move |cx| {
                    let _ = weak_view.update(cx, |view, cx| {
                        if view.apply_platform_backfill(gen, &outcome) {
                            view.report_counts_if_needed(cx);
                            cx.notify();
                        }
                    });
                });
            });
        });
        queue_summary_icons(&self.app_store, &summaries, cx);
    }

    /// 把 `lazy_backfill_platforms` 回填的平台写回本页持有的充实摘要副本（目录行已由 `AppStore` 写回）。
    fn apply_platform_backfill(&mut self, gen: u64, outcome: &PlatformBackfillOutcome) -> bool {
        if gen != self.session.board_gen || outcome.patched.is_empty() {
            return false;
        }
        let mut changed = false;
        for app in self.session.enriched_by_id.values_mut() {
            if !app.core.platforms.is_empty() {
                continue;
            }
            if let Some(platforms) = outcome.patched.get(&canonical_lookup_id(&app.core.id)) {
                app.core.platforms = platforms.clone();
                changed = true;
            }
        }
        changed
    }

    fn compute_visible_and_counts(
        &self,
        cx: &App,
    ) -> (Vec<DisplayTrendItem>, PlatformCounts, Vec<DisplayTrendItem>) {
        let matching_base = self.matching_base(cx);
        let all_rows = self.session.build_display_items(&matching_base);
        let store = self.app_store.read(cx);
        let mut resolved = store.platform_filter.resolved_other_ids.clone();
        for id in &self.session.confirmed_other_ids {
            resolved.insert(id.clone());
        }
        let (filtered, counts) = partition_trend_display(
            all_rows.clone(),
            &store.platform_filter.selected_platforms,
            &resolved,
        );
        (filtered, counts, all_rows)
    }

    fn report_counts_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.app_store.read(cx).current_view() != ViewType::Trends {
            return;
        }
        let (_, counts, _) = self.compute_visible_and_counts(cx);
        if self.last_reported_counts.as_ref() == Some(&counts) {
            return;
        }
        self.last_reported_counts = Some(counts);
        self.app_store.update(cx, |s, cx| {
            s.report_view_platform_counts(ViewType::Trends, Some(counts), cx);
        });
    }

    fn ensure_active_load(&mut self, cx: &mut Context<Self>) {
        let is_active = self.app_store.read(cx).current_view() == ViewType::Trends;
        if !is_active {
            return;
        }
        if !self.initial_load_started {
            self.fetch_board(false, cx);
        } else {
            self.report_counts_if_needed(cx);
        }
    }

    fn render_board_tabs(&self, locale: Locale, cx: &mut Context<Self>) -> impl IntoElement {
        let options: Vec<SegmentedOption<TrendBoardId>> = ALL_TREND_BOARDS
            .iter()
            .map(|board| SegmentedOption::new(*board, t(locale, board_title_key(*board))))
            .collect();
        SegmentedControl::new(
            "trends-board-tabs",
            self.session.opts.board,
            options,
            cx.listener(|this, board: &TrendBoardId, _, cx| {
                this.set_board(*board, cx);
            }),
        )
    }

    fn render_language_selector(&self, locale: Locale, cx: &mut Context<Self>) -> impl IntoElement {
        let current_label = self
            .session
            .opts
            .language
            .as_deref()
            .map(ToString::to_string)
            .unwrap_or_else(|| t(locale, "trends.all_languages").to_string());

        let view_all = cx.entity().downgrade();
        let mut menu_items = Vec::with_capacity(TREND_LANGUAGES.len() + 1);
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "trends.all_languages"), move |_, _, cx| {
                let _ = view_all.update(cx, |this, cx| {
                    this.set_language(None, cx);
                });
            })
            .checked(self.session.opts.language.is_none()),
        );
        for &lang in TREND_LANGUAGES {
            let selected = self
                .session
                .opts
                .language
                .as_deref()
                .is_some_and(|cur| cur.eq_ignore_ascii_case(lang));
            let view_lang = cx.entity().downgrade();
            menu_items.push(
                FlyoutMenuItem::action(lang, move |_, _, cx| {
                    let _ = view_lang.update(cx, |this, cx| {
                        this.set_language(Some(lang.to_string()), cx);
                    });
                })
                .checked(selected),
            );
        }

        let trigger = Button::new("trends-language-trigger")
            .outline()
            .small()
            .icon(Icon::new(YeziIcon::Code2).size(px(13.0)))
            .label(current_label);

        FlyoutMenu::new(trigger)
            .anchor(Anchor::TopRight)
            .min_width(px(148.0))
            .items(menu_items)
    }

    fn render_category_selector(&self, locale: Locale, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.session.opts.category.clone();
        let current_label = current
            .as_deref()
            .map(|c| category_name(locale, c))
            .unwrap_or_else(|| t(locale, "trends.all_categories").to_string());

        let view_all = cx.entity().downgrade();
        let mut menu_items = Vec::with_capacity(OFFICIAL_CATEGORIES.len() + 1);
        menu_items.push(
            FlyoutMenuItem::action(t(locale, "trends.all_categories"), move |_, _, cx| {
                let _ = view_all.update(cx, |this, cx| this.set_category(None, cx));
            })
            .checked(current.is_none()),
        );
        for &cat in OFFICIAL_CATEGORIES {
            let view_cat = cx.entity().downgrade();
            menu_items.push(
                FlyoutMenuItem::action(category_name(locale, cat), move |_, _, cx| {
                    let _ = view_cat.update(cx, |this, cx| {
                        this.set_category(Some(cat.to_string()), cx);
                    });
                })
                .checked(current.as_deref() == Some(cat)),
            );
        }

        let trigger = Button::new("trends-category-trigger")
            .outline()
            .small()
            .icon(Icon::new(YeziIcon::Tag).size(px(13.0)))
            .label(current_label);

        FlyoutMenu::new(trigger)
            .anchor(Anchor::TopRight)
            .min_width(px(148.0))
            .items(menu_items)
    }

    fn render_skeleton_rows(&self, cx: &App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let card_bg = theme.palette.bg_card;
        let border_subtle = theme.palette.border_subtle;
        let radius_lg = theme.radii.lg;
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .children((0..6).map(|idx| {
                div()
                    .id(ElementId::Name(format!("trend-skeleton-{idx}").into()))
                    .w_full()
                    .p(px(14.0))
                    .rounded(radius_lg)
                    .border_1()
                    .border_color(border_subtle)
                    .bg(card_bg)
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(skeleton_box(px(34.0).into(), px(28.0).into(), cx))
                    .child(skeleton_box(px(44.0).into(), px(44.0).into(), cx))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(skeleton_box(px(180.0).into(), px(14.0).into(), cx))
                            .child(skeleton_box(px(320.0).into(), px(12.0).into(), cx)),
                    )
            }))
    }
}

impl Render for TrendsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_active_load(cx);

        let locale = self.app_store.read(cx).library.settings.language;
        let (visible_rows, _, unfiltered_rows) = self.compute_visible_and_counts(cx);
        let board = self.session.opts.board;
        let platform_empty = self.app_store.read(cx).platform_filter.is_empty();
        let count_ready = !self.session.loading && self.session.error_kind.is_none();
        let visible_count = visible_rows.len();

        let board_tabs = self.render_board_tabs(locale, cx);
        let lang_selector = self.render_language_selector(locale, cx);
        let category_selector = self.render_category_selector(locale, cx);

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let header = div()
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
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Icon::new(YeziIcon::TrendingUp)
                                            .size(px(20.0))
                                            .text_color(palette.brand_primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme.typography.xl)
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(palette.text_primary)
                                            .child(t(locale, "trends.title")),
                                    )
                                    .when(count_ready, |this| {
                                        this.child(CountBadge::new(visible_count))
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .text_color(palette.text_tertiary)
                                    .child(t(locale, board_desc_key(board))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(category_selector)
                            .child(lang_selector)
                            .child(
                                Button::new("trends-refresh-btn")
                                    .outline()
                                    .small()
                                    .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.5)))
                                    .label(t(locale, "trends.refresh"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.fetch_board(true, cx);
                                    })),
                            ),
                    ),
            )
            .child(board_tabs);

        let stale_banner = self.session.stale.then(|| {
            StatusBanner::new(NoticeTone::Warning, t(locale, "trends.stale_notice"))
                .icon(YeziIcon::WifiOff)
                .action(
                    Button::new("trends-stale-refresh")
                        .secondary()
                        .xsmall()
                        .compact()
                        .label(t(locale, "trends.refresh"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.fetch_board(true, cx);
                        })),
                )
        });

        let error_banner = self.session.error_kind.map(|kind| {
            let tone = if kind == TrendErrorKind::RateLimited {
                NoticeTone::Warning
            } else {
                NoticeTone::Error
            };
            let msg = format!(
                "{} — {}",
                t(locale, "trends.error_title"),
                t(locale, error_desc_key(kind))
            );
            StatusBanner::new(tone, msg).action(
                Button::new("trends-error-retry")
                    .secondary()
                    .xsmall()
                    .compact()
                    .label(t(locale, "trends.retry"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fetch_board(true, cx);
                    })),
            )
        });

        let filter_empty =
            platform_empty || (!unfiltered_rows.is_empty() && visible_rows.is_empty());
        let content = if self.session.loading && unfiltered_rows.is_empty() && !platform_empty {
            self.render_skeleton_rows(cx).into_any_element()
        } else if filter_empty {
            FilterEmptyState::new(
                "trends-filter-reset",
                t(locale, "trends.empty_title"),
                t(locale, "trends.reset_device_filter"),
                cx.listener(|this, _, _, cx| {
                    this.app_store.update(cx, |s, cx| {
                        s.reset_platform_filter(cx);
                    });
                }),
            )
            .icon(YeziIcon::TrendingUp)
            .description(t(locale, "trends.empty_desc"))
            .into_any_element()
        } else if unfiltered_rows.is_empty() {
            EmptyState::new()
                .icon(YeziIcon::TrendingUp)
                .title(t(locale, "trends.empty_title"))
                .description(t(locale, "trends.empty_desc"))
                .action(
                    Button::new("trends-empty-refresh")
                        .secondary()
                        .small()
                        .label(t(locale, "trends.refresh"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.fetch_board(true, cx);
                        })),
                )
                .into_any_element()
        } else {
            let (catalog_ids, local_lookup) = {
                let store = self.app_store.read(cx);
                (
                    Rc::new(build_catalog_id_set(&store.catalog.full_catalog_apps)),
                    Rc::new(store.catalog.local_library_summaries.clone()),
                )
            };
            let rows = Rc::new(visible_rows);
            let store_rows = self.app_store.clone();
            AppRowList::new("trends-row-list", rows.len(), move |ix, _, cx| {
                build_trend_card(
                    &rows[ix],
                    board,
                    locale,
                    &catalog_ids,
                    &local_lookup,
                    &store_rows,
                    cx,
                )
            })
            .sizing_behavior(ListSizingBehavior::Infer)
            .into_any_element()
        };

        div()
            .id("trends-view-root")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(header)
            .when_some(stale_banner, |this, b| this.child(b))
            .when_some(error_banner, |this, b| this.child(b))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use yezi_core::trends::models::{TrendBoardStatus, TrendRepoItem};

    use super::trend_card::format_stars_gained;

    #[test]
    fn missing_stars_gained_formats_to_none() {
        assert_eq!(
            format_stars_gained(Locale::ZhCn, TrendBoardId::Daily, None),
            None
        );
        assert_eq!(
            format_stars_gained(Locale::ZhCn, TrendBoardId::Daily, Some(0)),
            None
        );
        assert!(
            format_stars_gained(Locale::ZhCn, TrendBoardId::Daily, Some(128))
                .as_deref()
                .is_some_and(|s| s.contains("128"))
        );
        assert!(
            format_stars_gained(Locale::ZhCn, TrendBoardId::Monthly, Some(300))
                .as_deref()
                .is_some_and(|s| s.contains("300"))
        );
    }

    #[gpui::test]
    fn trends_view_renders_stale_and_error_banners_and_resets_filter(
        cx: &mut gpui::TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            theme::init(cx);
            let s = AppStore::init(cx);
            s.update(cx, |s, cx| {
                s.navigate(ViewType::Trends, cx);
            });
            s
        });

        let view = cx.new(|cx| TrendsView::new(store.clone(), cx));
        view.update(cx, |v, cx| {
            v.set_test_response(
                TrendBoardResponse {
                    repos: vec![TrendRepoItem {
                        id: "rust-lang/rust".to_string(),
                        name: "rust".to_string(),
                        owner: "rust-lang".to_string(),
                        repo: "rust".to_string(),
                        stars: 100_000,
                        stars_gained: None,
                        forks: Some(12_000),
                        description: Some("Systems programming language".to_string()),
                        url: Some("https://github.com/rust-lang/rust".to_string()),
                    }],
                    status: TrendBoardStatus::Error,
                    error_kind: Some(TrendErrorKind::RateLimited),
                    stale: true,
                },
                cx,
            );
        });

        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert!(v.session.stale);
            assert_eq!(v.session.error_kind, Some(TrendErrorKind::RateLimited));
            assert_eq!(v.session.repos.len(), 1);
        });

        store.update(cx, |s, cx| {
            s.set_selected_platforms(std::collections::BTreeSet::new(), cx);
        });
        view.read_with(cx, |v, cx| {
            let (visible, _counts, unfiltered) = v.compute_visible_and_counts(cx);
            assert_eq!(unfiltered.len(), 1);
            assert!(visible.is_empty());
        });
    }
    fn sample_item(id: &str, stars_gained: Option<u64>) -> TrendRepoItem {
        let mut parts = id.split('/');
        let owner = parts.next().unwrap_or("o").to_string();
        let repo = parts.next().unwrap_or("r").to_string();
        TrendRepoItem {
            id: id.to_string(),
            name: repo.clone(),
            owner,
            repo,
            stars: 1_000,
            stars_gained,
            forks: Some(10),
            description: Some("trend repo".to_string()),
            url: Some(format!("https://github.com/{id}")),
        }
    }

    #[test]
    fn trend_rank_label_merges_rank_and_gain() {
        let mut session = TrendSessionState::default();
        let (gen, key) = session.begin_fetch(false);
        session.apply_board_response(
            gen,
            &key,
            TrendBoardResponse {
                repos: vec![sample_item("a/b", Some(42)), sample_item("c/d", None)],
                status: TrendBoardStatus::Ok,
                error_kind: None,
                stale: false,
            },
        );
        let rows = session.build_display_items(&[]);
        let first = trend_card::trend_rank_label(&rows[0], TrendBoardId::Daily, Locale::EnUs);
        assert!(first.starts_with("#1 · ") && first.contains("42"));
        assert_eq!(
            trend_card::trend_rank_label(&rows[1], TrendBoardId::Daily, Locale::EnUs),
            "#2"
        );
        let bare = trend_card::bare_trend_to_summary(&rows[1]);
        assert_eq!(bare.core.is_cataloged, Some(false));
        assert_eq!(bare.core.owner, "c");
    }

    #[gpui::test]
    fn trends_view_renders_rows_error_banners_filter_empty_and_patches_backfill(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::{size, VisualTestContext};
        use gpui_component::Root;

        let (store, view, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| s.navigate(ViewType::Trends, cx));
            let mut slot = None;
            let st = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let v = cx.new(|cx| TrendsView::new(st, cx));
                    slot = Some(v.clone());
                    cx.new(|cx| Root::new(v, window, cx))
                })
                .unwrap();
            (store, slot.unwrap(), handle)
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1000.0), px(720.0)));

        view.update(&mut vcx, |v, cx| {
            v.set_test_response(
                TrendBoardResponse {
                    repos: vec![
                        sample_item("acme/one", Some(12)),
                        sample_item("acme/two", None),
                    ],
                    status: TrendBoardStatus::Ok,
                    error_kind: None,
                    stale: true,
                },
                cx,
            );
        });
        let draw = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        };
        draw(&mut vcx);

        for kind in [
            TrendErrorKind::Network,
            TrendErrorKind::Timeout,
            TrendErrorKind::RateLimited,
            TrendErrorKind::Unavailable,
        ] {
            view.update(&mut vcx, |v, cx| {
                v.session.error_kind = Some(kind);
                cx.notify();
            });
            draw(&mut vcx);
        }

        // 充实后空平台条目经平台回填写回本页副本。
        let gen = view.update(&mut vcx, |v, _| {
            let mut summary =
                trend_card::bare_trend_to_summary(&v.session.build_display_items(&[])[1]);
            summary.core.is_cataloged = None;
            v.session
                .enriched_by_id
                .insert("acme/two".to_string(), summary);
            v.session.board_gen
        });
        let mut outcome = PlatformBackfillOutcome::default();
        outcome
            .patched
            .insert("acme/two".to_string(), vec!["linux".to_string()]);
        view.update(&mut vcx, |v, _| {
            assert!(!v.apply_platform_backfill(gen.wrapping_add(1), &outcome));
            assert!(v.apply_platform_backfill(gen, &outcome));
            assert_eq!(
                v.session.enriched_by_id["acme/two"].core.platforms,
                vec!["linux".to_string()]
            );
        });

        // 0 平台：渲染 FilterEmptyState 分支。
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(std::collections::BTreeSet::new(), cx);
        });
        draw(&mut vcx);

        // 离页：store 观察回调清空侧栏计数槽。
        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Latest, cx));
        vcx.run_until_parked();
        view.read_with(&vcx, |v, _| {
            assert!(!v.was_active);
            assert!(v.last_reported_counts.is_none());
        });
    }
}
