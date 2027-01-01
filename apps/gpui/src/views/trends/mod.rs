//! 趋势榜单视图（`TrendsView`）：6 榜分段切换、SWR 会话与异步充实、离线/分类错误横幅与平台过滤。

pub mod trend_card;
pub mod trend_session;

use crate::components::app_card::CardFocus as _;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, App, Context, Entity, IntoElement, ListSizingBehavior, Render,
    SharedString, Subscription, Window,
};
use gpui_component::Icon;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::IconLane;
use yezi_core::models::AppSummary;
use yezi_core::services::{encode_trend_board_pref, parse_trend_board_pref};
use yezi_core::trends::models::TrendBoardId;
#[cfg(test)]
use yezi_core::trends::models::TrendBoardResponse;
use yezi_core::FetchErrorKind;

use crate::app_runtime::{spawn_core, TaskSlot, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppRowList, FilterEmptyState, PageHeader, RevealOnFocus as _, SegmentedControl,
    SegmentedOption, StatusBanner,
};
use crate::i18n::{t, Locale};
use crate::stores::app_store::{AppStore, PlatformBackfillOutcome};
use crate::stores::navigation::ViewType;
use crate::stores::platform_filter::PlatformCounts;
use crate::stores::AppEvent;
use crate::theme::{NoticeTone, YeziTheme};
use crate::utils::time::now_epoch_ms;

use trend_card::build_trend_card;
use trend_session::{
    classify_trend_error, normalize_id, trend_row_visible, DisplayTrendItem, TrendSessionState,
    ALL_TREND_BOARDS, TRENDS_PREFS_KEY,
};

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

fn error_desc_key(kind: FetchErrorKind) -> &'static str {
    match kind {
        FetchErrorKind::Network => "trends.error_network",
        FetchErrorKind::Timeout => "trends.error_timeout",
        FetchErrorKind::RateLimited => "trends.error_rate_limited",
        FetchErrorKind::Unavailable => "trends.error_unavailable",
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
    icon_store.update(cx, |ic, cx| ic.queue_row_icons(&items, cx));
}

/// 趋势榜视图组件。
pub struct TrendsView {
    board_read: TaskSlot,
    cached_enrich_read: TaskSlot,
    online_enrich_read: TaskSlot,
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
            session.opts.board =
                parse_trend_board_pref(global.ui_pref(TRENDS_PREFS_KEY).as_deref());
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
            if this.was_active {
                this.report_counts_if_needed(cx);
                cx.notify();
            }
        });
        let account_sub = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| {
            if matches!(event, AppEvent::OAuthChanged) {
                // AppStore 已清理私有 L1；丢弃展示副本和上一账号的在途回调。
                this.invalidate_pending();
                this.session.enriched_by_id.clear();
                this.session.confirmed_other_ids.clear();
                if this.initial_load_started {
                    this.hydrate_from_cache(cx);
                    this.report_counts_if_needed(cx);
                }
                this.advance_icon_gate(cx);
                cx.notify();
            }
        });
        let was_active = app_store.read(cx).current_view() == ViewType::Trends;
        Self {
            board_read: TaskSlot::default(),
            cached_enrich_read: TaskSlot::default(),
            online_enrich_read: TaskSlot::default(),
            app_store,
            session,
            initial_load_started: false,
            last_reported_counts: None,
            was_active,
            _subscriptions: vec![store_sub, account_sub],
        }
    }

    fn invalidate_pending(&mut self) {
        self.board_read.cancel();
        self.cached_enrich_read.cancel();
        self.online_enrich_read.cancel();
        self.session.board_gen = self.session.board_gen.saturating_add(1);
        if self.session.loading || self.session.refreshing || self.session.enriching {
            self.session.loading = false;
            self.session.refreshing = false;
            self.session.enriching = false;
            self.initial_load_started = false;
        }
    }

    /// 离页时推进趋势图标水位（丢弃在途补图）并清空侧栏计数槽；在 store 观察回调中执行，
    /// 不依赖本视图离屏后不再触发的 `render`。
    fn sync_route(&mut self, cx: &mut Context<Self>) {
        let active = self.app_store.read(cx).current_view() == ViewType::Trends;
        if self.was_active && !active {
            self.last_reported_counts = None;
            self.invalidate_pending();
            self.advance_icon_gate(cx);
        }
        self.was_active = active;
    }

    /// 注入榜单会话以测试过期、失败和排序状态。
    #[cfg(test)]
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
        let json = encode_trend_board_pref(self.session.opts.board);
        drop(global.set_ui_pref(cx, TRENDS_PREFS_KEY, json));
    }

    fn set_board(&mut self, board: TrendBoardId, cx: &mut Context<Self>) {
        if self.session.opts.board == board {
            return;
        }
        self.session.opts.board = board;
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

    fn fetch_board(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        self.cached_enrich_read.cancel();
        self.online_enrich_read.cancel();
        self.initial_load_started = true;
        let (gen, cache_key) = self.session.begin_fetch(force_refresh);
        self.begin_icon_gate(cx);

        let board = self.session.opts.board;

        if !self.session.repos.is_empty() {
            self.hydrate_from_cache(cx);
        }
        self.report_counts_if_needed(cx);
        cx.notify();

        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            self.session.loading = false;
            self.session.refreshing = false;
            return;
        };
        let task = spawn_core(
            cx,
            async move {
                core.trends()
                    .get_trend_board(board, None, None, force_refresh)
                    .await
            },
            move |this, res, cx| {
                if gen != this.session.board_gen
                    || this.app_store.read(cx).current_view() != ViewType::Trends
                {
                    return;
                }
                match res {
                    Ok(resp) => {
                        if this.session.apply_board_response(gen, &cache_key, resp) {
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
        );
        self.board_read.replace(task);
    }

    fn hydrate_from_cache(&mut self, cx: &App) -> Vec<String> {
        let store = self.app_store.read(cx);
        self.session.collect_uncached_indexed(
            store.enrich_cache(),
            |key| store.catalog.trend_by_key(key).is_some(),
            now_epoch_ms(),
        )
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
        let uncached_ids = self.hydrate_from_cache(cx);
        if uncached_ids.is_empty() {
            self.start_online_enrich(gen, force_refresh, cx);
            return;
        }

        self.session.enriching = true;
        let task = spawn_core(
            cx,
            async move { core_batch.detail().get_repo_cards_batch(uncached_ids).await },
            move |this, res, cx| {
                if gen != this.session.board_gen
                    || this.app_store.read(cx).current_view() != ViewType::Trends
                {
                    return;
                }
                if let Ok(cards) = res {
                    this.app_store.update(cx, |s, _| {
                        let now = now_epoch_ms();
                        let confirmed = this.session.apply_hydrated_cards(
                            gen,
                            cards.into_iter().flatten(),
                            |card| s.restore_repo_card(card, now),
                        );
                        s.mark_platform_other_ids(&confirmed);
                    });
                    this.report_counts_if_needed(cx);
                    cx.notify();
                }
                this.start_online_enrich(gen, force_refresh, cx);
            },
        );
        self.cached_enrich_read.replace(task);
    }

    fn start_online_enrich(&mut self, gen: u64, force_refresh: bool, cx: &mut Context<Self>) {
        if gen != self.session.board_gen {
            return;
        }
        let store = self.app_store.read(cx);
        let requests = self.session.build_enrich_indexed(
            store.enrich_cache(),
            |key| store.catalog.trend_by_key(key).is_some(),
            now_epoch_ms(),
            force_refresh,
        );
        if requests.is_empty() {
            self.session.enriching = false;
            self.schedule_backfill_and_icons(force_refresh, cx);
            cx.notify();
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            self.session.enriching = false;
            return;
        };
        let board = Some(self.session.opts.board);
        self.session.enriching = true;
        let task = spawn_core(
            cx,
            async move {
                let res = core
                    .catalog()
                    .enrich_trend_repos(
                        requests,
                        board.map(|b| b.as_str().to_owned()),
                        force_refresh,
                    )
                    .await;
                (res, core.icons().lane_generation(IconLane::Trend))
            },
            move |this, (res, lane_gen), cx| {
                if gen != this.session.board_gen
                    || this.app_store.read(cx).current_view() != ViewType::Trends
                {
                    return;
                }
                this.pin_icon_gate(lane_gen, cx);
                this.session.enriching = false;
                if let Ok(results) = res {
                    this.apply_enrichment(gen, results, cx);
                }
                this.schedule_backfill_and_icons(force_refresh, cx);
                this.report_counts_if_needed(cx);
                cx.notify();
            },
        );
        self.online_enrich_read.replace(task);
    }

    fn apply_enrichment(
        &mut self,
        gen: u64,
        mut results: Vec<Option<yezi_core::services::TrendEnrichedCard>>,
        cx: &mut Context<Self>,
    ) {
        if self.session.board_gen != gen {
            return;
        }
        self.app_store.update(cx, |store, cx| {
            let now = now_epoch_ms();
            // 撤版和资产截断会修改搜索和 Star，必须先排除旧响应。
            results.retain(|result| {
                let Some(card) = result else { return false };
                let key = canonical_lookup_id(&card.summary.core.id);
                if let Some(ts) = store.enrich_cache().fresh_timestamp(&key, now) {
                    if !yezi_core::models::repo_card_is_fresh(card.updated_at, (now / 1000) as i64)
                        || (ts / 1000) as i64 > card.updated_at
                    {
                        if let Some(row) = store.enrich_cache().fresh_card(&key, now) {
                            self.session.enriched_by_id.insert(key, row.clone());
                        }
                        return false;
                    }
                }
                if card.assets_incomplete {
                    store.reset_repo_release(&card.summary);
                } else if card.confirmed_other {
                    store.apply_list_signals(
                        std::slice::from_ref(&card.summary),
                        &[],
                        std::slice::from_ref(&card.summary.core.id),
                        false,
                        cx,
                    );
                }
                true
            });
            store.update_enrich_cache(|cache| {
                self.session
                    .apply_online_summaries(gen, results.into_iter().flatten(), cache, now);
            });
        });
    }

    fn schedule_backfill_and_icons(&self, force_refresh: bool, cx: &mut Context<Self>) {
        let store = self.app_store.read(cx);
        let items = self
            .session
            .build_display_indexed(|key| store.catalog.trend_by_key(key));
        let cache = store.enrich_cache();
        let now = now_epoch_ms();
        let summaries: Vec<AppSummary> = items
            .iter()
            .filter(|row| {
                row.catalog_app.is_some()
                    || (!cache.is_private_repo(&row.lower_id)
                        && cache.fresh_card(&row.lower_id, now).is_some())
            })
            .filter_map(|row| row.best_summary().cloned())
            .collect();
        if summaries.is_empty() {
            return;
        }
        let weak_view = cx.entity().downgrade();
        let gen = self.session.board_gen;
        self.app_store.update(cx, |s, cx| {
            s.lazy_backfill_platforms_then(&summaries, force_refresh, cx, move |_, outcome, cx| {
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
    ) -> (Vec<DisplayTrendItem>, PlatformCounts, usize) {
        let store = self.app_store.read(cx);
        let mut resolved = store.platform_filter.resolved_other_ids.clone();
        resolved.extend(self.session.confirmed_other_ids.iter().cloned());
        let mut visible = Vec::new();
        let mut temporary_other = 0;
        let summaries = self
            .session
            .repos
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                let lower_id = normalize_id(&item.id);
                let summary = store
                    .catalog
                    .trend_by_key(&lower_id)
                    .or_else(|| self.session.enriched_by_id.get(&lower_id));
                let enrichment_loading = summary.is_none() && self.session.enriching;
                if summary.is_none() && !enrichment_loading {
                    temporary_other += 1;
                }
                if trend_row_visible(
                    summary,
                    enrichment_loading,
                    &store.platform_filter.selected_platforms,
                    &resolved,
                ) {
                    // Plan stable viewport keys, then borrow live summaries in the builder.
                    visible.push(DisplayTrendItem {
                        rank: idx + 1,
                        item: item.clone(),
                        lower_id,
                        catalog_app: None,
                        enriched_app: None,
                        enrichment_loading,
                    });
                }
                summary.map(|app| (app.core.id.as_str(), app.core.platforms.as_slice()))
            });
        let mut counts = crate::stores::selectors::count_platform_rows(summaries, &resolved);
        counts.other += temporary_other;
        (visible, counts, self.session.repos.len())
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
            .map(|board| {
                SegmentedOption::new(*board, t(locale, board_title_key(*board)))
                    .title(t(locale, board_desc_key(*board)))
            })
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
        let refresh_busy = self.session.loading || self.session.refreshing;

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        // Band 1: .page-header
        let title_band =
            PageHeader::new(t(locale, "trends.title")).count(count_ready.then_some(visible_count));

        // Band 2: .trends-toolbar (6-board segmented control)
        let toolbar_band = div()
            .w_full()
            .mb(px(8.0))
            .flex()
            .items_center()
            .child(board_tabs);

        // Band 3: .trends-meta (board description + 28×28 icon-only borderless refresh)
        let refresh_tip: SharedString = t(locale, "trends.refresh").into();
        let meta_band = div()
            .w_full()
            .mb(px(8.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_tertiary)
                    .child(t(locale, board_desc_key(board))),
            )
            .child(
                div()
                    .id("trends-refresh-btn")
                    .card_focus(palette.focus_ring, refresh_tip.clone())
                    .tab_stop(!refresh_busy)
                    .size(theme.space(28.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radii.sm)
                    .text_color(palette.text_tertiary)
                    .when(refresh_busy, |d| d.opacity(0.45).cursor_default())
                    .when(!refresh_busy, |d| {
                        d.cursor_pointer()
                            .hover(|s| {
                                s.bg(palette.bg_fill_control_hover)
                                    .text_color(palette.text_primary)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.fetch_board(true, cx);
                            }))
                    })
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(refresh_tip.clone()).build(window, cx)
                    })
                    .child(Icon::new(YeziIcon::RefreshCw).size(px(14.0)))
                    .reveal_on_focus(),
            );

        let show_cached =
            unfiltered_rows != 0 && (self.session.stale || self.session.error_kind.is_some());
        let content = if self.session.loading && unfiltered_rows == 0 && !platform_empty {
            div().into_any_element()
        } else if let Some(kind) = self.session.error_kind.filter(|_| !show_cached) {
            FilterEmptyState::new(
                "trends-error-retry",
                t(locale, "trends.error_title"),
                t(locale, "trends.retry"),
                cx.listener(|this, _, _, cx| {
                    this.fetch_board(true, cx);
                }),
            )
            .icon(YeziIcon::WifiOff)
            .danger_icon(true)
            .description(t(locale, error_desc_key(kind)))
            .into_any_element()
        } else if platform_empty || visible_rows.is_empty() {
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
        } else {
            let rows = Rc::new(visible_rows);
            let keys = rows.clone();
            let store_rows = self.app_store.clone();
            let view = cx.entity().downgrade();
            AppRowList::new("trends-row-list", rows.len(), move |ix, _, cx| {
                let mut row = rows[ix].clone();
                row.catalog_app = store_rows
                    .read(cx)
                    .catalog
                    .trend_by_key(&row.lower_id)
                    .cloned();
                if row.catalog_app.is_none() {
                    row.enriched_app = view.upgrade().and_then(|view| {
                        view.read(cx)
                            .session
                            .enriched_by_id
                            .get(&row.lower_id)
                            .cloned()
                    });
                }
                build_trend_card(&row, board, locale, &store_rows, cx)
            })
            .row_key(move |ix| keys[ix].lower_id.clone())
            .sizing_behavior(ListSizingBehavior::Infer)
            .into_any_element()
        };

        div()
            .id("trends-view-root")
            .w_full()
            .flex()
            .flex_col()
            .child(title_band)
            .child(toolbar_band)
            .child(meta_band)
            .when(show_cached, |root| {
                root.child(
                    div()
                        .debug_selector(|| "trends-cache-notice".into())
                        .mb(px(8.0))
                        .child(
                            StatusBanner::new(
                                NoticeTone::Warning,
                                t(locale, "trends.stale_notice"),
                            )
                            .icon(YeziIcon::WifiOff),
                        ),
                )
            })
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

    #[test]
    fn stars_gained_names_the_period_of_each_board() {
        let label = |board| format_stars_gained(Locale::ZhCn, board, Some(7)).unwrap();
        for board in [
            TrendBoardId::Daily,
            TrendBoardId::Rising,
            TrendBoardId::Healthy,
        ] {
            assert!(label(board).contains("今日"));
        }
        for board in [TrendBoardId::Weekly, TrendBoardId::New] {
            assert!(label(board).contains("本周"));
        }
        assert!(label(TrendBoardId::Monthly).contains("本月"));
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
                    growth_period: yezi_core::trends::models::GrowthPeriod::Week,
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
                        language: None,
                    }],
                    status: TrendBoardStatus::Error,
                    error_kind: Some(FetchErrorKind::RateLimited),
                    stale: true,
                    cached_at: None,
                },
                cx,
            );
        });

        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert!(v.session.stale);
            assert_eq!(v.session.error_kind, Some(FetchErrorKind::RateLimited));
            assert_eq!(v.session.repos.len(), 1);
        });

        store.update(cx, |s, cx| {
            s.set_selected_platforms(std::collections::BTreeSet::new(), cx);
        });
        view.read_with(cx, |v, cx| {
            let (visible, _counts, unfiltered) = v.compute_visible_and_counts(cx);
            assert_eq!(unfiltered, 1);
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
            language: None,
        }
    }

    #[gpui::test]
    fn trend_missing_card_counts_as_other_only_after_enrichment(cx: &mut gpui::TestAppContext) {
        use crate::stores::platform_filter::PlatformId;
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let view = cx.new(|cx| TrendsView::new(store.clone(), cx));
        view.update(cx, |v, cx| {
            let id = "org/missing";
            v.session.repos = vec![sample_item(id, None)];
            store.update(cx, |s, _| {
                s.platform_filter.set_selected([PlatformId::Windows].into())
            });
            v.session.enriching = true;
            let (rows, counts, _) = v.compute_visible_and_counts(cx);
            assert_eq!(rows.len(), 1);
            assert_eq!(counts.other, 0);
            v.session.enriching = false;
            v.apply_enrichment(v.session.board_gen, vec![None], cx);
            let (rows, counts, _) = v.compute_visible_and_counts(cx);
            assert!(rows.is_empty());
            assert_eq!(counts.other, 1);
            store.update(cx, |s, _| {
                s.platform_filter.set_selected([PlatformId::Other].into())
            });
            let (rows, _, _) = v.compute_visible_and_counts(cx);
            assert_eq!(rows.len(), 1);
            assert!(!rows[0].enrichment_loading);
            assert!(!store
                .read(cx)
                .platform_filter
                .resolved_other_ids
                .contains(id));
            assert!(store.read(cx).enrich_cache().peek_card(id).is_none());
        });
    }

    #[gpui::test]
    fn trend_session_incomplete_release_invalidates_windows_and_confirmed_other(
        cx: &mut gpui::TestAppContext,
    ) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let view = cx.new(|cx| TrendsView::new(store.clone(), cx));
        let now = now_epoch_ms();
        view.update(cx, |view, cx| {
            let gen = view.session.board_gen;
            for other in [true, false] {
                let id = if other { "org/empty" } else { "org/large" };
                view.session.repos = vec![sample_item(id, None)];
                let mut app =
                    trend_card::bare_trend_to_summary(&view.session.build_display_items(&[])[0]);
                app.core.is_cataloged = Some(false);
                app.core.latest_version = "v1".into();
                if !other {
                    app.core.platforms.push("windows".into());
                }
                store.update(cx, |s, cx| {
                    s.search.list_cache.write(
                        &crate::stores::SearchPageWrite {
                            query: id,
                            page: 1,
                            per_page: 20,
                            rows: std::slice::from_ref(&app),
                            has_more: false,
                            has_private: false,
                            now_ms: now,
                        },
                        &mut s.enrich_cache,
                    );
                    s.starred_session.write_page(
                        "user:alice",
                        1,
                        std::slice::from_ref(&app),
                        false,
                        now,
                    );
                    if other {
                        s.apply_list_signals(
                            std::slice::from_ref(&app),
                            &[],
                            &[id.into()],
                            false,
                            cx,
                        );
                        view.session.confirmed_other_ids.insert(id.into());
                    }
                });
                app.core.platforms.clear();
                app.core.latest_version = "v7".into();
                app.core.description = "fresh description".into();
                view.apply_enrichment(
                    gen,
                    vec![Some(yezi_core::services::TrendEnrichedCard {
                        summary: app,
                        updated_at: (now / 1000) as i64,
                        confirmed_other: false,
                        assets_incomplete: true,
                        failure: None,
                    })],
                    cx,
                );
                assert!(!view.session.confirmed_other_ids.contains(id));
                let mut delayed = view.session.enriched_by_id[id].clone();
                delayed.core.latest_version = "old".into();
                view.apply_enrichment(
                    gen,
                    vec![Some(yezi_core::services::TrendEnrichedCard {
                        summary: delayed,
                        updated_at: (now / 1000) as i64 - 1,
                        confirmed_other: true,
                        assets_incomplete: false,
                        failure: None,
                    })],
                    cx,
                );
                assert_eq!(view.session.enriched_by_id[id].core.latest_version, "v7");
                store.update(cx, |s, _| {
                    let search = s.search.list_cache.read(id, 1, 20, now).unwrap();
                    let (stars, _, _) = s.starred_session.read_page("user:alice", 1, now).unwrap();
                    for row in [&search.rows[0], &stars[0]] {
                        assert!(row.core.platforms.is_empty());
                        assert_eq!(row.core.latest_version, "v7");
                    }
                });
                let s = store.read(cx);
                let row = s.enrich_cache().fresh_card(id, now).unwrap();
                assert_eq!(row.core.description, "fresh description");
                assert!(row.core.platforms.is_empty());
                assert_eq!(row.core.latest_version, "v7");
                assert!(!s.enrich_cache().confirmed_other_fresh(id, now));
                let targets = crate::stores::select_list_lite_targets(
                    std::slice::from_ref(row),
                    &s.platform_filter.resolved_other_ids,
                    &s.platform_filter.inflight_backfill,
                    20,
                );
                assert_eq!(targets.len(), 1);
                assert_eq!(targets[0].key, id);
            }
        });
    }

    #[gpui::test]
    fn trends_logout_after_leaving_rejects_late_private_results(cx: &mut gpui::TestAppContext) {
        use yezi_core::models::HydratedRepoCard;
        use yezi_core::services::TrendEnrichedCard;

        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| s.navigate(ViewType::Trends, cx));
            store
        });
        let view = cx.new(|cx| TrendsView::new(store.clone(), cx));
        let now = now_epoch_ms();
        let (gen, cards) = view.update(cx, |v, cx| {
            v.set_test_response(
                TrendBoardResponse {
                    growth_period: yezi_core::trends::models::GrowthPeriod::Week,
                    repos: vec![
                        sample_item("acme/private", None),
                        sample_item("acme/public", None),
                    ],
                    status: TrendBoardStatus::Ok,
                    error_kind: None,
                    stale: false,
                    cached_at: None,
                },
                cx,
            );
            let gen = v.session.board_gen;
            let cards: Vec<_> = v
                .session
                .build_display_items(&[])
                .iter()
                .map(|row| HydratedRepoCard {
                    summary: trend_card::bare_trend_to_summary(row),
                    confirmed_other: true,
                    is_private: row.lower_id == "acme/private",
                    updated_at: (now / 1000) as i64,
                })
                .collect();
            store.update(cx, |s, _| {
                v.session.apply_hydrated_cards(gen, cards.clone(), |card| {
                    s.restore_repo_card(card, now)
                });
            });
            assert_eq!(v.session.enriched_by_id.len(), 2);
            v.session.enriching = true;
            (gen, cards)
        });
        store.update(cx, |s, cx| s.navigate(ViewType::Latest, cx));
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            assert!(v.session.board_gen > gen);
            assert!(!v.initial_load_started);
        });
        store.update(cx, |s, cx| s.trigger_app_event(AppEvent::OAuthChanged, cx));
        cx.run_until_parked();
        view.update(cx, |v, cx| {
            store.update(cx, |s, _| {
                v.session.apply_hydrated_cards(gen, cards.clone(), |card| {
                    s.restore_repo_card(card, now)
                });
                s.update_enrich_cache(|cache| {
                    v.session.apply_online_summaries(
                        gen,
                        [TrendEnrichedCard {
                            assets_incomplete: false,
                            failure: None,
                            confirmed_other: false,
                            summary: cards[0].summary.clone(),
                            updated_at: (now / 1000) as i64,
                        }],
                        cache,
                        now,
                    );
                    assert!(cache.peek_card("acme/private").is_none());
                    assert!(!cache.confirmed_other_fresh("acme/private", now));
                    assert!(cache.peek_card("acme/public").is_some());
                })
            });
            assert!(!v.session.enriched_by_id.contains_key("acme/private"));
            assert!(!v.session.confirmed_other_ids.contains("acme/private"));
        });
    }

    #[test]
    fn trend_rank_label_merges_rank_and_gain() {
        let mut session = TrendSessionState::default();
        let (gen, key) = session.begin_fetch(false);
        session.apply_board_response(
            gen,
            &key,
            TrendBoardResponse {
                growth_period: yezi_core::trends::models::GrowthPeriod::Week,
                repos: vec![sample_item("a/b", Some(42)), sample_item("c/d", None)],
                status: TrendBoardStatus::Ok,
                error_kind: None,
                stale: false,
                cached_at: None,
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

        let ((store, view), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| s.navigate(ViewType::Trends, cx));

                let st = store.clone();

                let v = cx.new(|cx| TrendsView::new(st, cx));

                ((store, v.clone()), Root::new(v, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1000.0), px(720.0)));

        view.update(&mut vcx, |v, cx| {
            v.set_test_response(
                TrendBoardResponse {
                    growth_period: yezi_core::trends::models::GrowthPeriod::Week,
                    repos: vec![
                        sample_item("acme/one", Some(12)),
                        sample_item("acme/two", None),
                    ],
                    status: TrendBoardStatus::Ok,
                    error_kind: None,
                    stale: true,
                    cached_at: None,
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

        assert!(vcx.debug_bounds("trends-cache-notice").is_some());

        for kind in [
            FetchErrorKind::Network,
            FetchErrorKind::Timeout,
            FetchErrorKind::RateLimited,
            FetchErrorKind::Unavailable,
        ] {
            view.update(&mut vcx, |v, cx| {
                v.session.error_kind = Some(kind);
                cx.notify();
            });
            draw(&mut vcx);
            assert!(vcx.debug_bounds("trends-cache-notice").is_some());
        }
        view.update(&mut vcx, |v, cx| {
            v.session.error_kind = None;
            v.session.stale = false;
            cx.notify();
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("trends-cache-notice").is_none());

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
