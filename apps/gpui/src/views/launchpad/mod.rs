//! 广场发现视图（`LaunchpadView`）：按需加载独立开发者的置顶推荐与最新上架清单，支持三档排序、乐观 Star/顶帖、深链高亮与讨论弹窗入口（ADR-0029 绝不写入主目录/亲和力）。

pub mod feed_state;
pub mod launchpad_card;
pub mod sort;

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, px, Anchor, AnyElement, App, Context, ElementId, Entity, IntoElement,
    Pixels, Render, SharedString, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{Disableable as _, Icon};
use yezi_core::icons::IconLane;
use yezi_core::launchpad::{LaunchpadEntry, LaunchpadFeedResponse};

use crate::app_runtime::{spawn_core, TaskSlot, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    CountBadge, EmptyState, FilterEmptyState, FlyoutMenu, FlyoutMenuItem, SegmentedControl,
    SegmentedOption, StatusBanner,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::LaunchpadDiscussionModal;
use crate::stores::app_store::AppStore;
use crate::stores::navigation::{OpenModal, ViewFocus, ViewType};
use crate::stores::platform_filter::{PlatformCounts, PlatformId};
use crate::stores::AppEvent;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::trends::queue_summary_icons;
use crate::views::view_shell::ViewShell;
use crate::views::viewport::Viewport;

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

/// 广场卡片栅格单列最小宽度（按可用宽度自动填充列数）。
pub const LAUNCHPAD_CARD_MIN_WIDTH: f32 = 320.0;
const LAUNCHPAD_GRID_GAP: f32 = 16.0;

/// 按容器宽度计算 `minmax(320px, 1fr)` 自适应列数（至少 1 列）。
pub fn launchpad_grid_columns(width_px: f32) -> usize {
    let cols =
        ((width_px + LAUNCHPAD_GRID_GAP) / (LAUNCHPAD_CARD_MIN_WIDTH + LAUNCHPAD_GRID_GAP)).floor();
    (cols.max(1.0)) as usize
}

/// 自适应列宽卡片栅格：每行 `cols` 个等宽槽位，末行以空槽补齐保持列宽一致。
fn adaptive_card_grid(
    id: &'static str,
    items: Vec<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let initial = launchpad_grid_columns(f32::from(window.viewport_size().width));
    let cols_state = window.use_keyed_state(ElementId::Name(id.into()), cx, |_, _| initial);
    let cols = (*cols_state.read(cx)).max(1);
    let probe = canvas(
        move |bounds, _, cx| {
            let next = launchpad_grid_columns(f32::from(bounds.size.width));
            if *cols_state.read(cx) != next {
                let st = cols_state.clone();
                cx.defer(move |cx| {
                    st.update(cx, |c, cx| {
                        if *c != next {
                            *c = next;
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

    let mut rows: Vec<AnyElement> = Vec::new();
    let mut iter = items.into_iter().peekable();
    while iter.peek().is_some() {
        let mut row: Vec<AnyElement> = iter
            .by_ref()
            .take(cols)
            .map(|el| div().flex_1().min_w_0().child(el).into_any_element())
            .collect();
        while row.len() < cols {
            row.push(div().flex_1().min_w_0().into_any_element());
        }
        rows.push(
            div()
                .w_full()
                .flex()
                .items_stretch()
                .gap(px(LAUNCHPAD_GRID_GAP))
                .children(row)
                .into_any_element(),
        );
    }
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(LAUNCHPAD_GRID_GAP))
        .child(probe)
        .children(rows)
        .into_any_element()
}
#[derive(Default)]
struct FeedProjection {
    spotlight: Vec<LaunchpadEntry>,
    recent: Vec<LaunchpadEntry>,
    unfiltered: usize,
    revision: u64,
}

struct FeedProjectionKey {
    feed_gen: u64,
    content_revision: u64,
    sort: LaunchpadSortMode,
    selected: BTreeSet<PlatformId>,
    resolved: HashSet<String>,
}

/// 广场视图组件。
pub struct LaunchpadView {
    feed_read: TaskSlot,
    pulse_read: TaskSlot,
    // Retain the request policy while an interrupted pulse awaits re-entry.
    pending_pulse_force: Option<bool>,
    app_store: Entity<AppStore>,
    state: LaunchpadFeedState,
    projection_key: Option<FeedProjectionKey>,
    projection: Rc<FeedProjection>,
    // ModalHost drops closed views. Hold only the controllers with outstanding writes;
    // their source is weak, so a close cannot cancel the receipt or create a cycle.
    writing: HashMap<(String, u64, Option<String>), Entity<LaunchpadDiscussionModal>>,
    initial_load_started: bool,
    highlighted_id: Option<String>,
    focus_clear_seq: u64,
    /// 深链高亮卡片顶部的窗口坐标（由卡片前置零高 `canvas` 在 prepaint 写入），供主内容区锚点滚动。
    focus_anchor_top: Rc<Cell<Option<Pixels>>>,
    last_reported_counts: Option<PlatformCounts>,
    /// 上一次观测到的路由活跃态，用于离页时推进图标水位并清空侧栏计数槽。
    was_active: bool,
    _subscriptions: Vec<Subscription>,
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
            this.sync_route(cx);
            if this.was_active {
                this.sync_active_feed(cx);
                cx.notify();
            }
        });
        // 登录态变化后 viewer 的 Star/顶帖状态随之改变，需强刷清单与讨论脉冲。
        let event_sub = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| {
            if let AppEvent::RepositoryStar {
                app_id,
                starred,
                stars,
            } = event
            {
                this.state.apply_star(app_id, *starred, *stars);
                this.refresh_projection(cx);
                cx.notify();
            }
            if matches!(event, AppEvent::OAuthChanged) {
                this.writing.clear();
                this.state.reset_viewer();
                this.refresh_projection(cx);
                this.cancel_reads();
                this.pending_pulse_force = None;
                if this.was_active {
                    this.load_feed(true, cx);
                } else {
                    this.initial_load_started = false;
                }
                cx.notify();
            }
        });
        let was_active = app_store.read(cx).current_view() == ViewType::Launchpad;
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |this, cx| {
                this.sync_route(cx);
                this.sync_active_feed(cx);
            });
        });
        Self {
            feed_read: TaskSlot::default(),
            pulse_read: TaskSlot::default(),
            pending_pulse_force: None,
            app_store,
            state: LaunchpadFeedState::default(),
            projection_key: None,
            projection: Rc::default(),
            writing: HashMap::new(),
            initial_load_started: false,
            highlighted_id: None,
            focus_clear_seq: 0,
            focus_anchor_top: Rc::new(Cell::new(None)),
            last_reported_counts: None,
            was_active,
            _subscriptions: vec![store_sub, event_sub],
        }
    }

    /// 离页时推进广场图标水位（丢弃在途补图）并清空侧栏计数槽；在 store 观察回调中执行，
    /// 不依赖本视图离屏后不再触发的 `render`。
    fn sync_route(&mut self, cx: &mut Context<Self>) {
        let active = self.app_store.read(cx).current_view() == ViewType::Launchpad;
        if self.was_active && !active {
            self.cancel_reads();
            self.last_reported_counts = None;
            self.advance_icon_gate(cx);
        } else if let (true, false, Some(force_refresh)) =
            (active, self.was_active, self.pending_pulse_force)
        {
            self.sync_discussions_pulse(self.state.feed_gen, force_refresh, cx);
        }
        self.was_active = active;
    }

    /// 供测试注入广场响应并校验排序、高亮与 ADR-0029 隔离约束。
    pub fn set_test_feed(&mut self, feed: LaunchpadFeedResponse, cx: &mut Context<Self>) {
        self.initial_load_started = true;
        let gen = self.state.begin_load(false);
        self.state.apply_feed_response(gen, feed);
        self.consume_focus_id_if_ready(cx);
        self.refresh_projection(cx);
        cx.notify();
    }

    /// 新一轮加载：推进水位丢弃上一轮在途补图，并在 core 分配 `IconLane::Launchpad` 世代前放开期望世代。
    fn begin_icon_gate(&self, cx: &mut Context<Self>) {
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            icon_store.update(cx, |s, _| {
                s.advance_launchpad_gate();
                s.set_launchpad_gate(None);
            });
        }
    }

    /// 绑定 core `get_launchpad_feed` 实际推进的 `IconLane::Launchpad` 世代。
    fn pin_icon_gate(&self, lane_gen: u64, cx: &mut Context<Self>) {
        if let Some(icon_store) = self.app_store.read(cx).icon_store() {
            icon_store.update(cx, |s, _| {
                s.set_launchpad_gate(Some(lane_gen));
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

    fn cancel_reads(&mut self) {
        self.feed_read.cancel();
        self.pulse_read.cancel();
        self.state.feed_gen = self.state.feed_gen.wrapping_add(1);
        if self.state.loading || self.state.refreshing {
            self.state.loading = false;
            self.state.refreshing = false;
            self.initial_load_started = false;
        }
    }

    fn load_feed(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        self.pulse_read.cancel();
        self.pending_pulse_force = None;
        self.initial_load_started = true;
        let gen = self.state.begin_load(force_refresh);
        self.begin_icon_gate(cx);
        cx.notify();

        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            self.state.loading = false;
            self.state.refreshing = false;
            return;
        };
        let task = spawn_core(
            cx,
            async move {
                let res = core.launchpad().get_launchpad_feed(force_refresh).await;
                (res, core.icons().lane_generation(IconLane::Launchpad))
            },
            move |this, (res, lane_gen), cx| {
                if gen != this.state.feed_gen
                    || this.app_store.read(cx).current_view() != ViewType::Launchpad
                {
                    return;
                }
                match res {
                    Ok(feed) => {
                        this.pin_icon_gate(lane_gen, cx);
                        this.state.apply_feed_response(gen, feed);
                        this.consume_focus_id_if_ready(cx);
                        this.preheat_and_backfill(cx);
                        this.refresh_projection(cx);
                        this.sync_discussions_pulse(gen, force_refresh, cx);
                    }
                    Err(err) => {
                        this.state.apply_feed_error(gen, err.to_string());
                    }
                }
                cx.notify();
            },
        );
        self.feed_read.replace(task);
    }

    fn sync_discussions_pulse(&mut self, gen: u64, force_refresh: bool, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            return;
        };
        self.pending_pulse_force = Some(force_refresh);
        crate::frame_trace::count("24.launchpad.pulse.started");
        let captured_versions = self.state.capture_mutation_versions();
        let watermark = self.app_store.read(cx).repository_star_watermark();
        let task = spawn_core(
            cx,
            async move {
                core.launchpad()
                    .sync_launchpad_discussions(force_refresh)
                    .await
            },
            move |this, res, cx| {
                if !this.accept_discussion_pulse(gen, cx) {
                    return;
                }
                if let Ok(pulses) = res {
                    this.apply_discussion_pulse(gen, &pulses, &captured_versions, watermark, cx);
                }
            },
        );
        self.pulse_read.replace(task);
    }

    fn accept_discussion_pulse(&mut self, gen: u64, cx: &App) -> bool {
        if gen != self.state.feed_gen
            || self.app_store.read(cx).current_view() != ViewType::Launchpad
        {
            return false;
        }
        self.pending_pulse_force = None;
        true
    }

    pub(crate) fn apply_discussion_pulse(
        &mut self,
        gen: u64,
        pulses: &[yezi_core::launchpad::LaunchpadPulseItem],
        versions: &HashMap<String, u64>,
        watermark: u64,
        cx: &mut Context<Self>,
    ) {
        let changed = self.app_store.update(cx, |store, cx| {
            self.state
                .apply_pulse_items(gen, pulses, versions, |pulse| {
                    store.accept_repository_star_pulse(pulse, watermark, cx)
                })
        });
        if changed {
            self.refresh_projection(cx);
            cx.notify();
        }
    }

    fn preheat_and_backfill(&self, cx: &mut Context<Self>) {
        let dedup = self.state.deduplicated_summaries();
        if dedup.is_empty() {
            return;
        }
        // ADR-0029：绝不写入 full_catalog_apps / 亲和力，仅用于本页平台标签懒补齐与图标下载；
        // 回填结果写回本页 Feed 副本。
        let weak_view = cx.entity().downgrade();
        let gen = self.state.feed_gen;
        self.app_store.update(cx, |s, cx| {
            s.lazy_backfill_platforms_then(&dedup, false, cx, move |_, outcome, cx| {
                let patched = outcome.patched.clone();
                cx.defer(move |cx| {
                    let _ = weak_view.update(cx, |view, cx| {
                        if view.state.apply_platform_backfill(gen, &patched) {
                            view.refresh_projection(cx);
                            cx.notify();
                        }
                    });
                });
            });
        });
        queue_summary_icons(&self.app_store, &dedup, cx);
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
        self.request_focus_scroll(cx);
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

    /// 请求主内容区在高亮卡片完成布局后滚动定位到该卡片。
    fn request_focus_scroll(&self, cx: &mut Context<Self>) {
        self.focus_anchor_top.set(None);
        let anchor = Rc::clone(&self.focus_anchor_top);
        cx.defer(move |cx| {
            if let Some(shell) = ViewShell::try_global(cx) {
                shell.update(cx, |shell, cx| {
                    shell.scroll_to_anchor_after_render(move |_, _| anchor.get(), cx);
                });
            }
        });
    }

    fn require_login_or_proceed(&self, cx: &mut Context<Self>) -> bool {
        let logged_in = self.app_store.read(cx).library.active_login().is_some();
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

    pub(crate) fn discussion_entry(
        &self,
        app_id: &str,
    ) -> Option<&yezi_core::launchpad::LaunchpadEntry> {
        self.state.entry(app_id)
    }

    pub(crate) fn update_discussion(
        &mut self,
        repo: &str,
        number: u64,
        votes: Option<(bool, u64)>,
        comments: Option<Option<u64>>,
        cx: &mut Context<Self>,
    ) {
        self.state.apply_discussion(repo, number, votes, comments);
        self.refresh_projection(cx);
        cx.notify();
    }

    pub(crate) fn writing_discussion(
        &self,
        repo: &str,
        number: u64,
        app_id: Option<&str>,
    ) -> Option<Entity<LaunchpadDiscussionModal>> {
        self.writing
            .get(&(repo.to_ascii_lowercase(), number, app_id.map(normalize_id)))
            .cloned()
    }

    pub(crate) fn track_discussion_write(
        &mut self,
        repo: &str,
        number: u64,
        app_id: Option<&str>,
        pending: Option<Entity<LaunchpadDiscussionModal>>,
        cx: &mut Context<Self>,
    ) {
        let key = (repo.to_ascii_lowercase(), number, app_id.map(normalize_id));
        if let Some(entity) = pending {
            self.writing.insert(key, entity);
        } else {
            self.writing.remove(&key);
        }
        cx.notify();
    }

    pub(crate) fn card_vote_pending(&self, app_id: &str) -> bool {
        self.state.upvote_pending(app_id)
    }

    pub(crate) fn upvote_busy(&self, app_id: &str) -> bool {
        self.card_vote_pending(app_id)
            || self.state.entry(app_id).is_some_and(|entry| {
                self.writing_discussion(
                    &entry.discussion_repo,
                    entry.discussion_number,
                    Some(app_id),
                )
                .is_some()
            })
    }

    pub(crate) fn star_busy(&self, app_id: &str, cx: &App) -> bool {
        let star = self.app_store.read(cx).repository_star(app_id);
        self.state.refreshing || self.state.star_pending(app_id) || star.pending || star.unavailable
    }

    fn open_discussion(&self, app_id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.state.entry(app_id) else {
            return;
        };
        let modal = OpenModal::LaunchpadDiscussion {
            source: cx.weak_entity(),
            discussion_repo: entry.discussion_repo.clone(),
            discussion_number: entry.discussion_number,
            app_id: Some(entry.summary.core.id.clone()),
        };
        self.app_store
            .update(cx, |store, cx| store.open_modal(modal, cx));
    }

    pub(crate) fn handle_toggle_star(&mut self, app_id: &str, cx: &mut Context<Self>) {
        if !self.require_login_or_proceed(cx) || self.star_busy(app_id, cx) {
            return;
        }
        let Some((previous, version)) = self.state.begin_star(app_id) else {
            return;
        };
        let id = app_id.to_owned();
        let source = cx.weak_entity();
        let started = self.app_store.update(cx, |store, cx| {
            store.request_repository_star(app_id, Some(!previous), cx, move |cx| {
                let _ = source.update(cx, |view, cx| {
                    view.state.finish_star(&id, version);
                    cx.notify();
                });
            })
        });
        if !started {
            self.state.finish_star(app_id, version);
        }
        cx.notify();
    }

    fn handle_toggle_upvote(&mut self, app_id: &str, cx: &mut Context<Self>) {
        if !self.require_login_or_proceed(cx) || self.upvote_busy(app_id) {
            return;
        }
        let Some(entry) = self.state.entry(app_id) else {
            return;
        };
        let repo = entry.discussion_repo.clone();
        let number = entry.discussion_number;
        let node_id = entry.discussion_node_id.clone();
        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            return;
        };
        let Some((prev_upvoted, ver)) = self.state.begin_vote(app_id) else {
            return;
        };
        cx.notify();

        let coord = (repo.clone(), number);
        let target_id = app_id.to_string();
        let locale = self.app_store.read(cx).library.settings.language;
        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_upvote(&repo, number, node_id.as_deref(), prev_upvoted)
                    .await
            },
            move |this, res, cx| {
                if !this.state.finish_vote(&target_id, ver) {
                    return;
                }
                match res {
                    Ok(result) => {
                        this.state.apply_discussion(
                            &coord.0,
                            coord.1,
                            Some((result.viewer_has_upvoted, result.upvote_count)),
                            None,
                        );
                        this.refresh_projection(cx);
                    }
                    Err(err) => {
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

    fn refresh_projection(&mut self, cx: &mut Context<Self>) {
        let store = self.app_store.read(cx);
        if store.current_view() != ViewType::Launchpad {
            return;
        }
        let selected = &store.platform_filter.selected_platforms;
        let resolved = &store.platform_filter.resolved_other_ids;
        if self.projection_key.as_ref().is_some_and(|key| {
            key.feed_gen == self.state.feed_gen
                && key.content_revision == self.state.content_revision
                && key.sort == self.state.sort_mode
                && &key.selected == selected
                && &key.resolved == resolved
                && self.last_reported_counts.is_some()
        }) {
            return;
        }
        // Sample the recommendation clock when this projection changes, not on every paint.
        let (spotlight, recent, counts, unfiltered) =
            self.state
                .partitioned_views(selected, resolved, current_epoch_ms());
        self.projection_key = Some(FeedProjectionKey {
            feed_gen: self.state.feed_gen,
            content_revision: self.state.content_revision,
            sort: self.state.sort_mode,
            selected: selected.clone(),
            resolved: resolved.clone(),
        });
        self.projection = Rc::new(FeedProjection {
            spotlight,
            recent,
            unfiltered,
            revision: self.projection.revision.wrapping_add(1),
        });
        if self.last_reported_counts.as_ref() != Some(&counts) {
            self.last_reported_counts = Some(counts);
            self.app_store.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Launchpad, Some(counts), cx);
            });
        }
    }

    fn sync_active_feed(&mut self, cx: &mut Context<Self>) {
        if !self.was_active {
            return;
        }
        if !self.initial_load_started {
            self.load_feed(false, cx);
        }
        self.refresh_projection(cx);
        self.consume_focus_id_if_ready(cx);
    }

    fn render_submit_menu(
        &self,
        id: &'static str,
        primary: bool,
        locale: Locale,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
                .icon(YeziIcon::SearchCheck),
            ];
        if let Some(url) = issue_url {
            items.push(
                FlyoutMenuItem::action(t(locale, "launchpad.submit_issue"), move |_, _, cx| {
                    crate::utils::external::open_external_url(&url, cx);
                })
                .icon(YeziIcon::FilePlus),
            );
        }
        if let Some(url) = web_url {
            items.push(
                FlyoutMenuItem::action(t(locale, "launchpad.submit_web"), move |_, _, cx| {
                    crate::utils::external::open_external_url(&url, cx);
                })
                .icon(YeziIcon::BookOpen),
            );
        }

        let theme = YeziTheme::global(_cx);
        let trigger = Button::new(id)
            .h(theme.space(28.0))
            .px(px(8.0))
            .text_size(theme.typography.sm)
            .icon(Icon::new(YeziIcon::Plus).size(px(13.0)))
            .label(t(locale, "launchpad.submit"));
        let trigger = if primary {
            trigger.primary()
        } else {
            trigger.secondary()
        };

        FlyoutMenu::new(trigger)
            .anchor(Anchor::TopRight)
            .min_width(px(280.0))
            .items(items)
    }
}

/// 为深链高亮卡片前置零高探针，在 prepaint 记录卡片顶部窗口坐标供锚点滚动使用。
fn with_focus_anchor(
    card: AnyElement,
    focused: bool,
    anchor: &Rc<Cell<Option<Pixels>>>,
) -> AnyElement {
    if !focused {
        return card;
    }
    let anchor = Rc::clone(anchor);
    div()
        .w_full()
        .child(
            canvas(
                move |bounds, _, _| anchor.set(Some(bounds.origin.y)),
                |_, _, _, _| {},
            )
            .w_full()
            .h(px(0.0)),
        )
        .child(card)
        .into_any_element()
}

impl Render for LaunchpadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = self.app_store.read(cx).library.settings.language;
        let submit_menu = self.render_submit_menu("launchpad-submit-trigger", false, locale, cx);
        let empty_submit_menu = self.render_submit_menu("launchpad-empty-submit", true, locale, cx);

        let now_ms = current_epoch_ms();
        let projection = self.projection.clone();
        let spotlight = &projection.spotlight;
        let recent_items = &projection.recent;
        let total_unfiltered = projection.unfiltered;

        let entity_star = cx.entity().clone();
        let entity_upvote = cx.entity().clone();
        let discussion = cx.weak_entity();
        let handlers = LaunchpadCardHandlers {
            on_open_discussion: Rc::new(move |id, cx| {
                let _ = discussion.update(cx, |view, cx| view.open_discussion(id, cx));
            }),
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

        let counts_ready = !self.state.loading && self.state.error.is_none();
        let platform_empty = self.app_store.read(cx).platform_filter.is_empty();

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
                    this.refresh_projection(cx);
                    cx.notify();
                }
            }),
        )
        .size(crate::components::SegmentedSize::Compact);

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let refresh_loading =
            self.state.loading || self.state.refreshing || self.state.has_pending_stars();
        let refresh_tip: SharedString = t(locale, "launchpad.refresh").into();

        let header = div()
            .w_full()
            .mt(px(16.0))
            .mb(px(16.0))
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.0))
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
                            .gap(px(6.0))
                            .child(
                                Icon::new(YeziIcon::Megaphone)
                                    .size(px(18.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "launchpad.title")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_secondary)
                            .child(t(locale, "launchpad.subtitle")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("launchpad-refresh-btn")
                            .size(theme.space(28.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme.radii.sm)
                            .text_color(palette.text_secondary)
                            .when(refresh_loading, |d| d.opacity(0.45).cursor_default())
                            .when(!refresh_loading, |d| {
                                d.cursor_pointer()
                                    .hover(|s| {
                                        s.bg(palette.bg_hover).text_color(palette.text_primary)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.load_feed(true, cx);
                                    }))
                            })
                            .tooltip(move |window, cx| {
                                gpui_component::tooltip::Tooltip::new(refresh_tip.clone())
                                    .build(window, cx)
                            })
                            .child(Icon::new(YeziIcon::RefreshCw).size(px(13.0))),
                    )
                    .child(submit_menu),
            );

        let is_stale = self
            .state
            .feed
            .as_ref()
            .is_some_and(|feed| feed.is_stale || self.state.error.is_some());
        let stale_banner = is_stale.then(|| {
            StatusBanner::new(NoticeTone::Warning, t(locale, "launchpad.stale_notice"))
                .icon(YeziIcon::WifiOff)
                .action(
                    Button::new("launchpad-stale-refresh")
                        .disabled(refresh_loading)
                        .ghost()
                        .h(theme.space(28.0))
                        .px(px(8.0))
                        .text_size(theme.typography.sm)
                        .label(t(locale, "launchpad.refresh"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.load_feed(true, cx);
                        })),
                )
        });

        let body = if self.state.loading && self.state.feed.is_none() {
            div().into_any_element()
        } else if self.state.feed.is_none() && self.state.error.is_some() {
            FilterEmptyState::new(
                "launchpad-empty-retry",
                t(locale, "launchpad.error_title"),
                t(locale, "launchpad.retry"),
                cx.listener(|this, _, _, cx| {
                    this.load_feed(true, cx);
                }),
            )
            .icon(YeziIcon::WifiOff)
            .description(t(locale, "launchpad.error_desc"))
            .into_any_element()
        } else if platform_empty
            || (total_unfiltered > 0 && spotlight.is_empty() && recent_items.is_empty())
        {
            FilterEmptyState::new(
                "launchpad-filter-reset",
                t(locale, "launchpad.filter_empty_title"),
                t(locale, "launchpad.reset_device_filter"),
                cx.listener(|this, _, _, cx| {
                    this.app_store.update(cx, |s, cx| {
                        s.reset_platform_filter(cx);
                    });
                }),
            )
            .description(t(locale, "launchpad.filter_empty_desc"))
            .into_any_element()
        } else if total_unfiltered == 0 {
            EmptyState::new()
                .icon(YeziIcon::Rocket)
                .icon_size(px(32.0))
                .title(t(locale, "launchpad.empty_title"))
                .description(t(locale, "launchpad.empty_desc"))
                .action(empty_submit_menu)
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
                    let card = render_launchpad_card(
                        LaunchpadCardProps {
                            entry,
                            section: "spotlight",
                            focused,
                            star_busy: self.star_busy(&entry.summary.core.id, cx),
                            upvote_busy: self.upvote_busy(&entry.summary.core.id),
                            now_ms,
                            locale,
                        },
                        store_ref,
                        &handlers,
                        cx,
                    );
                    with_focus_anchor(card, focused, &self.focus_anchor_top)
                })
                .collect();

            let text_primary = palette.text_primary;
            let section_title_size = theme.typography.base;
            let row_pitch = theme.space(180.0);
            let spotlight_count = spotlight_cards.len();
            let recent_count = recent_items.len();
            let spotlight_grid = (!spotlight_cards.is_empty()).then(|| {
                adaptive_card_grid("launchpad-spotlight-grid", spotlight_cards, window, cx)
            });
            let recent_grid = (recent_count != 0).then(|| {
                let highlighted = self.highlighted_id.clone();
                let in_spotlight = highlighted.as_ref().is_some_and(|key| {
                    spotlight
                        .iter()
                        .any(|e| normalize_id(&e.summary.core.id) == *key)
                });
                let target = highlighted
                    .as_ref()
                    .filter(|_| !in_spotlight)
                    .and_then(|key| {
                        recent_items
                            .iter()
                            .position(|e| normalize_id(&e.summary.core.id) == *key)
                    })
                    .map(|index| (index, self.focus_anchor_top.clone()));
                let view = cx.weak_entity();
                let items = projection.clone();
                let key_items = projection.clone();
                let anchor = self.focus_anchor_top.clone();
                Viewport::new(
                    "launchpad-recent-grid",
                    recent_count,
                    row_pitch,
                    move |start, columns, _, cx| {
                        let Some(view) = view.upgrade() else {
                            return div().into_any_element();
                        };
                        let view = view.read(cx);
                        let mut row = div()
                            .w_full()
                            .flex()
                            .items_stretch()
                            .gap(px(LAUNCHPAD_GRID_GAP));
                        for i in start..start + columns {
                            let mut cell = div().flex_1().min_w_0();
                            if let Some(entry) = items.recent.get(i) {
                                let key = normalize_id(&entry.summary.core.id);
                                let focused = highlighted.as_ref() == Some(&key);
                                let card = render_launchpad_card(
                                    LaunchpadCardProps {
                                        entry,
                                        section: "recent",
                                        focused,
                                        star_busy: view.star_busy(&entry.summary.core.id, cx),
                                        upvote_busy: view.upvote_busy(&entry.summary.core.id),
                                        now_ms,
                                        locale,
                                    },
                                    &view.app_store,
                                    &handlers,
                                    cx,
                                );
                                cell = cell.child(with_focus_anchor(
                                    card,
                                    focused && !in_spotlight,
                                    &anchor,
                                ));
                            }
                            row = row.child(cell);
                        }
                        row.when(start + columns < recent_count, |row| {
                            row.pb(px(LAUNCHPAD_GRID_GAP))
                        })
                        .into_any_element()
                    },
                )
                .grid(launchpad_grid_columns)
                .keyed(move |idx| normalize_id(&key_items.recent[idx].summary.core.id))
                .revision(projection.revision)
                .target_top(target)
                .variable_height()
                .keyboard_overscan()
                .reveal_focused_row()
            });

            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(24.0))
                .when_some(spotlight_grid, |this, grid| {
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
                                    .gap(px(6.0))
                                    .child(
                                        Icon::new(YeziIcon::Pin)
                                            .size(px(15.0))
                                            .text_color(text_primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(section_title_size)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .text_color(text_primary)
                                            .child(t(locale, "launchpad.spotlight_title")),
                                    )
                                    .child(CountBadge::new(spotlight_count)),
                            )
                            .child(grid),
                    )
                })
                .child(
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
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(section_title_size)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .text_color(text_primary)
                                                .child(t(locale, "launchpad.recent_title")),
                                        )
                                        .when(counts_ready, |this| {
                                            this.child(CountBadge::new(recent_count))
                                        }),
                                )
                                .child(sort_tabs),
                        )
                        .when_some(recent_grid, |this, grid| this.child(grid)),
                )
                .into_any_element()
        };

        div()
            .id("launchpad-view-root")
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .when_some(stale_banner, |this, b| {
                this.child(
                    div()
                        .debug_selector(|| "launchpad-cache-notice".into())
                        .mb(px(16.0))
                        .child(b),
                )
            })
            .child(body)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::theme;
    use yezi_core::launchpad::{LaunchpadEntry, LaunchpadMaker};
    use yezi_core::models::{AppCore, AppSummary};

    #[gpui::test]
    fn issue28_launchpad_visible_work_and_route_write(cx: &mut gpui::TestAppContext) {
        use crate::frame_trace as trace;
        use gpui::{size, VisualTestContext};
        use gpui_component::Root;
        const N: usize = 200;
        let ((store, view, shell), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| s.navigate(ViewType::Launchpad, cx));
                let view = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
                view.update(cx, |v, cx| {
                    v.set_test_feed(
                        LaunchpadFeedResponse {
                            spotlight: vec![],
                            items: (0..N)
                                .map(|i| {
                                    make_entry(
                                        &format!("alice/issue28-{i:03}"),
                                        false,
                                        &["windows"],
                                    )
                                })
                                .collect(),
                            discussions_repo: "yezi/discussions".to_owned(),
                            submit_issue_url: String::new(),
                            submit_web_url: String::new(),
                            generated_at: None,
                            cached_at: None,
                            is_stale: false,
                        },
                        cx,
                    )
                });
                let shown = view.clone();
                let shell = cx.new(|cx| {
                    ViewShell::new(
                        store.clone(),
                        move |_, _, _| shown.clone().into_any_element(),
                        cx,
                    )
                });
                ViewShell::install_global(cx, &shell);
                ((store, view, shell.clone()), Root::new(shell, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1120.), px(635.)));
        let draw = |vcx: &mut VisualTestContext| {
            vcx.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
            })
        };
        for _ in 0..3 {
            draw(&mut vcx);
            vcx.run_until_parked();
        }
        trace::enable_for_test();
        for _ in 0..6 {
            draw(&mut vcx);
        }
        let parts = trace::value("28.launchpad.partition");
        let cards = trace::value("28.launchpad.card");
        // Only keyboard input: overscan must expose the next row to the existing
        // scrollbar's focus-reveal, instead of wrapping at the visible slice.
        use crate::components::app_card::press_card_key;
        let mut keyboard_y = 0.0_f32;
        for _ in 0..240 {
            press_card_key(&mut vcx, "tab");
            vcx.run_until_parked();
            keyboard_y = shell.read_with(&vcx, |s, _| s.current_scroll_y());
            if keyboard_y > 630.0 {
                break;
            }
        }
        assert!(
            (630.0..1100.0).contains(&keyboard_y),
            "Tab must advance beyond the first viewport: {keyboard_y}"
        );
        let mut backward_y = keyboard_y;
        for _ in 0..240 {
            press_card_key(&mut vcx, "shift-tab");
            vcx.run_until_parked();
            backward_y = shell.read_with(&vcx, |s, _| s.current_scroll_y());
            if backward_y + 300.0 < keyboard_y {
                break;
            }
        }
        assert!(
            (300.0..560.0).contains(&(keyboard_y - backward_y)) && backward_y > 0.0,
            "Shift+Tab must reveal the previous virtual rows: {backward_y}"
        );
        let focus_rows = trace::value("28.viewport.keyboard_row");
        let focus_scrolls = trace::value("28.viewport.keyboard_scroll");
        assert!(focus_rows > 8 && focus_scrolls > 3);
        eprintln!("28 launchpad keyboard scroll forward={keyboard_y:.1} backward={backward_y:.1}, card-row focuses={focus_rows}, real reveals={focus_scrolls}");
        store.update(&mut vcx, |s, _| {
            s.navigation.launchpad_focus_id = Some("alice/issue28-186".into())
        });
        draw(&mut vcx);
        let render_wrote = store.read_with(&vcx, |s, _| s.navigation.launchpad_focus_id.is_none());
        store.update(&mut vcx, |s, cx| {
            s.open_launchpad_item("alice/issue28-186", cx)
        });
        for _ in 0..12 {
            draw(&mut vcx);
            vcx.run_until_parked();
        }
        let y = shell.read_with(&vcx, |s, _| s.current_scroll_y());
        assert_eq!(
            view.read_with(&vcx, |v, _| v.highlighted_id.clone())
                .as_deref(),
            Some("alice/issue28-186")
        );
        assert!(y > 2000., "far deep link must actually scroll, got {y}");
        eprintln!("28 launchpad frames=6 entries={N} partition={parts} cards={cards} draw_wrote_store={render_wrote} anchor_scroll_y={y:.1}");
        assert!(cards > 0);
        assert_eq!(parts, 0, "same visible input must reuse the partition");
        assert!(cards < 120, "build only visible+overscan cards: {cards}");
        assert!(!render_wrote, "render consumed an unnotified Store focus");
        let bounds = vcx
            .debug_bounds("lp-card-recent-alice/issue28-186")
            .expect("a far deep link must bring the target into the virtual draw");
        let clip = shell.read_with(&vcx, |s, _| s.scroll_handle().bounds());
        assert!(bounds.top() < clip.bottom() && bounds.bottom() > clip.top());
        let anchor_offset = f32::from(bounds.top() - clip.top());
        assert!(
            (-4.0..48.0).contains(&anchor_offset),
            "far deep link must align near the top, got {anchor_offset:.1}"
        );
        eprintln!("28 launchpad resolved visual anchor offset={anchor_offset:.1}");
        vcx.simulate_resize(size(px(615.), px(635.)));
        for _ in 0..6 {
            draw(&mut vcx);
            vcx.run_until_parked();
        }
        let grid = crate::views::viewport::record(|| draw(&mut vcx));
        assert!(grid.iter().any(|row| row.count == N && row.cols == 1));
        assert!(
            grid.iter().any(|row| row.start.abs_diff(186) <= 3),
            "keep the anchor across grid reflow: {grid:?}"
        );
        // Live same-generation state and filter changes must invalidate the cached projection.
        let gen = view.read_with(&vcx, |v, _| v.state.feed_gen);
        let calls = trace::value("28.launchpad.partition");
        view.update(&mut vcx, |v, cx| {
            v.update_discussion("yezi/discussions", 5, Some((true, 99)), None, cx)
        });
        view.read_with(&vcx, |v, _| {
            assert_eq!(v.state.feed_gen, gen);
            assert!(v
                .projection
                .recent
                .iter()
                .all(|entry| entry.discussion_upvotes == 99));
        });
        assert_eq!(trace::value("28.launchpad.partition"), calls + 1);
        store.update(&mut vcx, |st, cx| {
            st.set_selected_platforms(BTreeSet::new(), cx)
        });
        vcx.run_until_parked();
        view.read_with(&vcx, |v, _| {
            assert!(v.projection.recent.is_empty());
            assert_eq!(v.projection.unfiltered, N);
        });
    }

    pub(crate) fn make_entry(id: &str, pinned: bool, platforms: &[&str]) -> LaunchpadEntry {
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
                released_at: None,
                alternatives: Vec::new(),
            },
        };
        LaunchpadEntry {
            summary: s,
            maker_note: "自荐一句话".to_string(),
            maker_note_en: Some("One-liner".to_string()),
            qq_group_url: None,
            discord_invite_url: None,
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
            discussion_comments_count: Some(3),
            discussion_upvotes: 7,
            is_pinned: pinned,
            pin_until: None,
            pin_tier: None,
            viewer_has_starred: false,
            viewer_has_upvoted: false,
        }
    }

    #[gpui::test]
    fn card_keyboard_skips_launchpad_preview_and_keeps_child_actions_local(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::components::app_card::press_card_key;
        use gpui_component::Root;

        struct Cards {
            store: Entity<AppStore>,
            discussions: Rc<Cell<usize>>,
            votes: Rc<Cell<usize>>,
        }

        impl Render for Cards {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let entry = make_entry("alice/tool", false, &["windows"]);
                let card = |section, preview_disabled| {
                    let votes = self.votes.clone();
                    let discussions = self.discussions.clone();
                    render_launchpad_card(
                        LaunchpadCardProps {
                            entry: &entry,
                            section,
                            focused: false,
                            star_busy: false,
                            upvote_busy: false,
                            now_ms: 0.,
                            locale: Locale::ZhCn,
                        },
                        &self.store,
                        &LaunchpadCardHandlers {
                            on_toggle_upvote: Rc::new(move |_, _| votes.set(votes.get() + 1)),
                            on_toggle_star: Rc::new(|_, _| panic!("unexpected star")),
                            on_open_discussion: Rc::new(move |_, _| {
                                discussions.set(discussions.get() + 1)
                            }),
                            preview_disabled,
                        },
                        cx,
                    )
                };
                div()
                    .child(div().h(px(230.)).child(card("preview", true)))
                    .child(div().h(px(230.)).child(card("feed", false)))
            }
        }

        let discussions = Rc::new(Cell::new(0));
        let votes = Rc::new(Cell::new(0));
        let (store, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);

                let view = cx.new(|_| Cards {
                    store: store.clone(),
                    discussions: discussions.clone(),
                    votes: votes.clone(),
                });

                (store, Root::new(view, window, cx))
            });
        let mut vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        for key in ["tab", "enter", "space"] {
            press_card_key(&mut vcx, key);
        }
        assert_eq!(discussions.get(), 2);
        for key in ["tab", "space"] {
            press_card_key(&mut vcx, key);
        }
        assert_eq!(
            store.update(cx, |s, cx| s.close_top_modal(cx)),
            Some(OpenModal::DeveloperProfile {
                login: "alice".into()
            })
        );
        for key in ["tab", "enter"] {
            press_card_key(&mut vcx, key);
        }
        assert_eq!(votes.get(), 1);
        assert_eq!(discussions.get(), 2);
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn icon_fallback_reaches_home_plaza_and_detail(cx: &mut gpui::TestAppContext) {
        use crate::modals::AppDetailModal;
        use crate::stores::AdmitIconHitArgs;
        use crate::views::featured::ShelfCard;
        use gpui_component::Root;

        const ID: &str = "alice/tool";
        struct Routes {
            store: Entity<AppStore>,
            detail: Entity<AppDetailModal>,
            route: usize,
        }
        impl Render for Routes {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let entry = make_entry(ID, true, &["windows"]);
                match self.route {
                    0 => {
                        ShelfCard::new("home", entry.summary, self.store.clone()).into_any_element()
                    }
                    1 => render_launchpad_card(
                        LaunchpadCardProps {
                            entry: &entry,
                            section: "pinned",
                            focused: false,
                            star_busy: false,
                            upvote_busy: false,
                            now_ms: 0.,
                            locale: Locale::ZhCn,
                        },
                        &self.store,
                        &LaunchpadCardHandlers {
                            on_toggle_upvote: Rc::new(|_, _| {}),
                            on_toggle_star: Rc::new(|_, _| {}),
                            on_open_discussion: Rc::new(|_, _| {}),
                            preview_disabled: false,
                        },
                        cx,
                    )
                    .into_any_element(),
                    _ => self.detail.clone().into_any_element(),
                }
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let corrupt = dir.path().join("corrupt.png");
        std::fs::write(&corrupt, b"not a png").unwrap();
        let readme = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/brand/icons/32x32.png");
        let ((icons, view), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, _| {
                    s.catalog
                        .set_full_catalog_apps(vec![make_entry(ID, true, &[]).summary]);
                });
                let icons = store.read(cx).icon_store().unwrap();
                let detail = cx.new(|cx| AppDetailModal::new(store.clone(), ID.into(), false, cx));
                let view = cx.new(|_| Routes {
                    store,
                    detail,
                    route: 0,
                });

                ((icons, view.clone()), Root::new(view, window, cx))
            });
        let mut vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
        for (image, selector) in [
            (true, "app-icon-image-alice/tool"),
            (false, "app-icon-fallback-alice/tool"),
        ] {
            icons.update(cx, |s, cx| {
                if image {
                    s.admit_icon_hit(AdmitIconHitArgs::local(ID, readme.clone()).level(4), cx);
                    s.admit_icon_hit(AdmitIconHitArgs::local(ID, corrupt.clone()).level(1), cx);
                } else {
                    s.admit_icon_hit(AdmitIconHitArgs::explicit_badge(ID).force(true), cx);
                    assert!(
                        !s.admit_icon_hit(AdmitIconHitArgs::local(ID, readme.clone()).level(1), cx)
                            .accepted
                    );
                }
            });
            for route in 0..3 {
                view.update(cx, |v, cx| {
                    v.route = route;
                    cx.notify();
                });
                for _ in 0..5 {
                    vcx.update(|w, cx| {
                        w.refresh();
                        w.draw(cx).clear(cx);
                    });
                    vcx.run_until_parked();
                }
                assert!(
                    vcx.debug_bounds(selector).is_some(),
                    "{selector} missing on route {route}"
                );
                icons.read_with(cx, |s, _| {
                    assert_eq!(s.resolved_path(ID), image.then_some(&readme));
                    assert_eq!(s.is_explicit_badge(ID), !image);
                });
            }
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

        view.update(cx, |v, cx| v.open_discussion("alice/tool-one", cx));
        let modal = store.read_with(cx, |s, _| s.navigation.top_modal().cloned());
        let Some(OpenModal::LaunchpadDiscussion {
            source,
            app_id: Some(id),
            ..
        }) = modal
        else {
            panic!("expected a discussion with a shared feed");
        };
        let (previous, version) = view.update(cx, |v, _| v.state.begin_star(&id).unwrap());
        source.upgrade().unwrap().read_with(cx, |v, cx| {
            let entry = v.discussion_entry(&id).unwrap();
            assert_eq!(entry.viewer_has_starred, previous);
            assert!(v.star_busy(&id, cx));
        });
        store.update(cx, |s, cx| s.close_top_modal(cx));
        view.update(cx, |v, cx| {
            assert!(v.state.finish_star(&id, version));
            assert!(!v.star_busy(&id, cx));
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
    #[test]
    fn launchpad_grid_columns_follow_minmax_320() {
        assert_eq!(launchpad_grid_columns(200.0), 1);
        assert_eq!(launchpad_grid_columns(655.0), 1);
        assert_eq!(launchpad_grid_columns(656.0), 2);
        assert_eq!(launchpad_grid_columns(1000.0), 3);
        assert_eq!(launchpad_grid_columns(1600.0), 4);
    }

    #[test]
    fn feed_state_keeps_pulse_node_id_backfills_platforms_and_drops_stale_gen() {
        use yezi_core::launchpad::LaunchpadPulseItem;
        let mut state = LaunchpadFeedState::default();
        let stale_gen = state.begin_load(false);
        let gen = state.begin_load(false);
        let feed = LaunchpadFeedResponse {
            spotlight: vec![],
            items: vec![make_entry("alice/tool-one", false, &[])],
            discussions_repo: String::new(),
            submit_issue_url: String::new(),
            submit_web_url: String::new(),
            generated_at: None,
            cached_at: None,
            is_stale: false,
        };
        assert!(!state.apply_feed_response(stale_gen, feed.clone()));
        assert!(state.apply_feed_response(gen, feed));

        let pulse = LaunchpadPulseItem {
            id: "alice/tool-one".to_string(),
            discussion_repo: "yezi/discussions".to_string(),
            discussion_number: 5,
            discussion_node_id: Some("D_node".to_string()),
            discussion_upvotes: Some(9),
            discussion_comments_count: None,
            comments_unavailable: false,
            viewer_has_upvoted: None,
            stars: None,
            forks: None,
            latest_version: None,
            viewer_has_starred: None,
        };
        assert!(
            state.apply_pulse_items(gen, &[pulse], &state.capture_mutation_versions(), |_| true)
        );
        let entry = &state.feed.as_ref().unwrap().items[0];
        assert_eq!(entry.discussion_node_id.as_deref(), Some("D_node"));
        assert_eq!(entry.discussion_upvotes, 9);

        let mut patched = std::collections::HashMap::new();
        patched.insert("alice/tool-one".to_string(), vec!["windows".to_string()]);
        assert!(!state.apply_platform_backfill(stale_gen, &patched));
        assert!(state.apply_platform_backfill(gen, &patched));
        assert_eq!(
            state.feed.as_ref().unwrap().items[0].summary.core.platforms,
            vec!["windows".to_string()]
        );
    }

    #[gpui::test]
    fn issue24_launchpad_reentry_restarts_only_the_interrupted_pulse(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::app_runtime::{bootstrap_core, build_tokio_runtime};
        use crate::frame_trace;
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use std::sync::Arc;
        use yezi_core::runtime::BootstrapOptions;

        struct DropProbe(Arc<AtomicBool>);
        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.0.store(true, SeqCst);
            }
        }

        cx.executor().allow_parking();
        let (store, view) = cx.update(|cx| {
            let store = AppStore::init(cx);
            store.update(cx, |s, cx| s.navigate(ViewType::Launchpad, cx));
            let view = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
            (store, view)
        });
        view.update(cx, |v, cx| {
            v.set_test_feed(
                LaunchpadFeedResponse {
                    spotlight: vec![],
                    items: vec![make_entry("alice/tool-one", false, &["windows"])],
                    discussions_repo: "yezi/discussions".to_owned(),
                    submit_issue_url: String::new(),
                    submit_web_url: String::new(),
                    generated_at: None,
                    cached_at: None,
                    is_stale: false,
                },
                cx,
            );
        });

        let temp = tempfile::tempdir().unwrap();
        let runtime = build_tokio_runtime().unwrap();
        let mut opts = BootstrapOptions::new(runtime.handle().clone());
        opts.data_dir = Some(temp.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = bootstrap_core(&runtime, opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);
        // A brand-new DB has no Launchpad manifest: the real resumed Core
        // pulse returns an empty successful response without using the network.
        cx.update(|cx| YeziGlobal::init(cx, core, runtime));
        frame_trace::enable_for_test();
        let started = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicBool::new(false));
        let obsolete = Rc::new(Cell::new(false));
        let (release_old, held) = tokio::sync::oneshot::channel::<()>();
        let first_gen = view.update(cx, |v, cx| {
            let first_gen = v.state.feed_gen;
            v.pending_pulse_force = Some(true);
            let task = spawn_core(
                cx,
                {
                    let started = started.clone();
                    let dropped = dropped.clone();
                    async move {
                        let _probe = DropProbe(dropped);
                        started.store(true, SeqCst);
                        let _ = held.await;
                    }
                },
                {
                    let obsolete = obsolete.clone();
                    move |v, (), cx| {
                        if v.accept_discussion_pulse(first_gen, cx) {
                            obsolete.set(true);
                        }
                    }
                },
            );
            v.pulse_read.replace(task);
            first_gen
        });

        crate::test_support::wait_until(cx, |_| started.load(SeqCst));
        store.update(cx, |s, cx| s.navigate(ViewType::Home, cx));
        crate::test_support::wait_until(cx, |_| dropped.load(SeqCst));
        assert!(release_old.send(()).is_err());
        assert!(!obsolete.get());
        view.read_with(cx, |v, _| {
            assert!(!v.was_active);
            assert!(v.initial_load_started);
            assert_eq!(v.pending_pulse_force, Some(true));
        });

        store.update(cx, |s, cx| s.navigate(ViewType::Launchpad, cx));
        crate::test_support::wait_until(cx, |cx| {
            let v = view.read(cx);
            v.was_active
                && v.pending_pulse_force.is_none()
                && frame_trace::value("24.launchpad.pulse.started") == 1
        });
        view.update(cx, |v, cx| {
            assert_eq!(v.state.feed_gen, first_gen + 1);
            assert!(!v.accept_discussion_pulse(first_gen, cx));
            assert_eq!(v.state.feed.as_ref().unwrap().items.len(), 1);
        });

        store.update(cx, |s, cx| s.navigate(ViewType::Home, cx));
        cx.run_until_parked();
        assert!(!view.read_with(cx, |v, _| v.was_active));
        store.update(cx, |s, cx| s.navigate(ViewType::Launchpad, cx));
        cx.run_until_parked();
        assert!(view.read_with(cx, |v, _| v.was_active));
        assert_eq!(frame_trace::value("24.launchpad.pulse.started"), 1);
        assert!(!obsolete.get());
        println!(
            "YEZI24_LAUNCHPAD aborted=1 resumed=1 obsolete_applied=0 settled_reentries_refetched=0"
        );
    }

    #[gpui::test]
    fn launchpad_view_renders_spotlight_stale_and_filter_empty_and_cleans_up_off_page(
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
                store.update(cx, |s, cx| s.open_launchpad_item("alice/tool-one", cx));

                let st = store.clone();

                let v = cx.new(|cx| LaunchpadView::new(st, cx));

                ((store, v.clone()), Root::new(v, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1200.0), px(800.0)));
        view.update(&mut vcx, |v, cx| {
            v.set_test_feed(
                LaunchpadFeedResponse {
                    spotlight: vec![make_entry("alice/tool-spotlight", true, &["windows"])],
                    items: vec![make_entry("alice/tool-one", false, &["windows"])],
                    discussions_repo: "yezi/discussions".to_string(),
                    submit_issue_url: String::new(),
                    submit_web_url: String::new(),
                    generated_at: None,
                    cached_at: None,
                    is_stale: true,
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
        assert!(vcx.debug_bounds("launchpad-cache-notice").is_some());
        view.update(&mut vcx, |v, cx| {
            v.state.feed.as_mut().unwrap().is_stale = false;
            let gen = v.state.begin_load(true);
            v.state.apply_feed_error(gen, "offline");
            cx.notify();
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("launchpad-cache-notice").is_some());
        view.read_with(&vcx, |v, _| {
            assert_eq!(v.highlighted_id.as_deref(), Some("alice/tool-one"));
            assert!(v.focus_anchor_top.get().is_some());
        });

        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(std::collections::BTreeSet::new(), cx);
        });
        draw(&mut vcx);

        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Trends, cx));
        vcx.run_until_parked();
        view.read_with(&vcx, |v, _| {
            assert!(!v.was_active);
            assert!(v.last_reported_counts.is_none());
        });
    }
}
