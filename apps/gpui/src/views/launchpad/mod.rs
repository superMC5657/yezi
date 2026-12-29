//! 广场发现视图（`LaunchpadView`）：按需加载独立开发者的置顶推荐与最新上架清单，支持搜索与分类筛选、三档排序、乐观 Star/顶帖、深链定位与项目弹窗入口（ADR-0029 绝不写入主目录/亲和力）。

pub mod feed_state;
pub mod launchpad_card;
pub mod sort;

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, px, Anchor, AnyElement, App, Context, Entity, Focusable as _,
    IntoElement, Pixels, Render, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{InputEvent, InputState};
use gpui_component::{Disableable as _, Icon};
use yezi_core::config::CardSize;
use yezi_core::launchpad::submission::LaunchpadCategoryKey;
#[cfg(test)]
use yezi_core::launchpad::LaunchpadFeedResponse;
use yezi_core::launchpad::{LaunchpadEntry, LaunchpadFilter};

use crate::app_runtime::{spawn_core, TaskSlot, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::controls::fill_menu_trigger;
use crate::components::settings_row::{SettingsField, SettingsSelect};
use crate::components::{
    layout, localized_category_label, ActionButton, CardGrid, CountBadge, EmptyState,
    FilterEmptyState, FlyoutMenu, FlyoutMenuItem, PageHeader, SegmentedControl, SegmentedOption,
    StatusBanner,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::LaunchpadDiscussionModal;
use crate::stores::app_store::AppStore;
use crate::stores::navigation::{OpenModal, ViewFocus, ViewType};
use crate::stores::platform_filter::{PlatformCounts, PlatformId};
use crate::stores::AppEvent;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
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
    filter: LaunchpadFilter,
}

/// 广场视图组件。
pub struct LaunchpadView {
    #[cfg(test)]
    test_vote: Option<tests::CardVoteStub>,
    #[cfg(test)]
    opened_links: std::cell::RefCell<Vec<String>>,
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
    /// 首次绘制时创建，输入框需要窗口。
    search_input: Option<Entity<InputState>>,
    /// 筛选条件由程序清空后，下次绘制时同步清空输入框。
    clear_search: bool,
    highlighted_id: Option<String>,
    focus_clear_seq: u64,
    /// 深链高亮卡片顶部的窗口坐标（由卡片前置零高 `canvas` 在 prepaint 写入），供主内容区锚点滚动。
    focus_anchor_top: Rc<Cell<Option<Pixels>>>,
    last_reported_counts: Option<PlatformCounts>,
    /// 上一次观测到的路由活跃态，用于离页时取消在途读取并清空侧栏计数槽。
    was_active: bool,
    _subscriptions: Vec<Subscription>,
}

impl LaunchpadView {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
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
            #[cfg(test)]
            test_vote: None,
            #[cfg(test)]
            opened_links: Default::default(),
            feed_read: TaskSlot::default(),
            pulse_read: TaskSlot::default(),
            pending_pulse_force: None,
            app_store,
            state: LaunchpadFeedState::default(),
            projection_key: None,
            projection: Rc::default(),
            writing: HashMap::new(),
            initial_load_started: false,
            search_input: None,
            clear_search: false,
            highlighted_id: None,
            focus_clear_seq: 0,
            focus_anchor_top: Rc::new(Cell::new(None)),
            last_reported_counts: None,
            was_active,
            _subscriptions: vec![store_sub, event_sub],
        }
    }

    /// 离页时取消在途读取并清空侧栏计数槽；在 store 观察回调中执行，
    /// 不依赖本视图离屏后不再触发的 `render`。
    fn sync_route(&mut self, cx: &mut Context<Self>) {
        self.sync_route_at(|| (current_epoch_ms() / 1000.0) as i64, cx);
    }

    fn sync_route_at(&mut self, now: impl FnOnce() -> i64, cx: &mut Context<Self>) {
        let active = self.app_store.read(cx).current_view() == ViewType::Launchpad;
        if active
            && !self.was_active
            && self.state.feed.as_ref().is_some_and(|feed| {
                feed.cached_at
                    .is_some_and(|at| !yezi_core::services::launchpad::current_snapshot(at, now()))
            })
        {
            self.state.feed = None;
            self.pending_pulse_force = None;
            self.initial_load_started = false;
            self.highlighted_id = None;
            self.refresh_projection(cx);
        }
        if self.was_active && !active {
            self.cancel_reads();
            self.last_reported_counts = None;
        } else if let (true, false, Some(force_refresh)) =
            (active, self.was_active, self.pending_pulse_force)
        {
            self.sync_discussions_pulse(self.state.feed_gen, force_refresh, cx);
        }
        self.was_active = active;
    }

    /// 供测试注入广场响应并校验排序、高亮与 ADR-0029 隔离约束。
    #[cfg(test)]
    pub fn set_test_feed(&mut self, feed: LaunchpadFeedResponse, cx: &mut Context<Self>) {
        self.initial_load_started = true;
        let gen = self.state.begin_load(false);
        self.state.apply_feed_response(gen, feed);
        self.consume_focus_id_if_ready(cx);
        self.refresh_projection(cx);
        cx.notify();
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
        cx.notify();

        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            self.state.loading = false;
            self.state.refreshing = false;
            return;
        };
        let task = spawn_core(
            cx,
            async move { core.launchpad().get_launchpad_feed(force_refresh).await },
            move |this, res, cx| {
                if gen != this.state.feed_gen
                    || this.app_store.read(cx).current_view() != ViewType::Launchpad
                {
                    return;
                }
                match res {
                    Ok(feed) => {
                        this.state.apply_feed_response(gen, feed);
                        this.consume_focus_id_if_ready(cx);
                        this.refresh_projection(cx);
                        this.sync_discussions_pulse(gen, force_refresh, cx);
                    }
                    Err(err) => {
                        this.feed_failed(gen, err.to_string(), cx);
                    }
                }
                cx.notify();
            },
        );
        self.feed_read.replace(task);
    }

    fn feed_failed(&mut self, generation: u64, error: String, cx: &mut Context<Self>) {
        if self.state.apply_feed_error(generation, error) {
            self.highlighted_id = None;
            self.refresh_projection(cx);
            self.consume_focus_id_if_ready(cx);
            cx.notify();
        }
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
                this.finish_discussion_pulse(gen, res, &captured_versions, watermark, cx);
            },
        );
        self.pulse_read.replace(task);
    }

    fn finish_discussion_pulse(
        &mut self,
        gen: u64,
        result: yezi_core::AppResult<Vec<yezi_core::launchpad::LaunchpadPulseItem>>,
        versions: &HashMap<String, u64>,
        watermark: u64,
        cx: &mut Context<Self>,
    ) {
        if self.accept_discussion_pulse(gen, cx) {
            if let Ok(pulses) = result {
                self.apply_discussion_pulse(gen, &pulses, versions, watermark, cx);
            }
        }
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

    /// 消费一次性定位目标，与点击卡片同一结果；不在清单里的作品打开应用详情。
    fn consume_focus_id_if_ready(&mut self, cx: &mut Context<Self>) {
        let settled = self.state.feed.is_some()
            || (self.state.error.is_some() && !self.state.loading && !self.state.refreshing);
        if !settled || !self.was_active {
            return;
        }
        let navigation = &self.app_store.read(cx).navigation;
        if navigation
            .launchpad_focus_id
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
        {
            return;
        }
        let Some(focus_id) = self
            .app_store
            .update(cx, |s, _| s.navigation.consume_launchpad_focus())
        else {
            return;
        };
        self.reset_filter(cx);
        self.open_entry(&focus_id, cx);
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

    /// 清单尚未返回时沿用弹窗的初始坐标。项目从清单移除后按解绑处理。
    pub(crate) fn discussion_binding(&self, app_id: &str) -> Option<(&str, u64)> {
        if self.state.error.is_some() {
            return Some(("", 0));
        }
        self.state.feed.as_ref()?;
        Some(
            self.discussion_entry(app_id)
                .filter(|e| e.has_discussion())
                .map_or(("", 0), |entry| {
                    (entry.discussion_repo.as_str(), entry.discussion_number)
                }),
        )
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

    /// 点击卡片与深链共用：有讨论时打开项目弹窗，否则打开应用详情。
    fn open_entry(&self, app_id: &str, cx: &mut Context<Self>) {
        match self.state.entry(app_id) {
            Some(entry) if entry.has_discussion() => self.open_project(entry, cx),
            entry => {
                let id = entry
                    .map_or(app_id, |entry| &entry.summary.core.id)
                    .to_owned();
                self.app_store.update(cx, |store, cx| {
                    store.open_launchpad_project(
                        OpenModal::AppDetail {
                            app_id: id,
                            force_refresh: false,
                        },
                        cx,
                    );
                });
            }
        }
    }

    /// 讨论入口；没有绑定讨论时只打开清单给出的外部链接。
    fn open_discussion(&self, app_id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.state.entry(app_id) else {
            return;
        };
        if entry.has_discussion() {
            self.open_project(entry, cx);
        } else if yezi_core::services::system::validate_external_http_url(&entry.discussion_url)
            .is_ok()
        {
            #[cfg(test)]
            self.opened_links
                .borrow_mut()
                .push(entry.discussion_url.clone());
            #[cfg(not(test))]
            crate::utils::external::open_external_url(&entry.discussion_url, cx);
        }
    }

    fn open_project(&self, entry: &LaunchpadEntry, cx: &mut Context<Self>) {
        let modal = OpenModal::LaunchpadDiscussion {
            source: cx.weak_entity(),
            discussion_repo: entry.discussion_repo.clone(),
            discussion_number: entry.discussion_number,
            app_id: Some(entry.summary.core.id.clone()),
        };
        self.app_store
            .update(cx, |store, cx| store.open_launchpad_project(modal, cx));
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
        let bound = self
            .state
            .entry(app_id)
            .is_some_and(LaunchpadEntry::has_discussion);
        if !bound {
            self.open_discussion(app_id, cx);
            return;
        }
        if !self.require_login_or_proceed(cx) || self.upvote_busy(app_id) {
            return;
        }
        let Some(feed_state::CardVote {
            repo,
            number,
            node: node_id,
            upvoted: prev_upvoted,
            version: ver,
        }) = self.state.begin_card_vote(app_id)
        else {
            return;
        };
        cx.notify();

        let coord = (repo.clone(), number);
        let target_id = app_id.to_string();
        let locale = self.app_store.read(cx).library.settings.language;
        let finish =
            move |this: &mut Self,
                  res: yezi_core::AppResult<yezi_core::launchpad::LaunchpadUpvoteResult>,
                  cx: &mut Context<Self>| {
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
            };
        #[cfg(test)]
        if let Some(send) = &self.test_vote {
            let result = send(&repo, number, node_id.as_deref(), prev_upvoted);
            finish(self, result, cx);
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| std::sync::Arc::clone(&g.core)) else {
            self.state.finish_vote(app_id, ver);
            return;
        };
        spawn_core(
            cx,
            async move {
                core.launchpad()
                    .toggle_launchpad_upvote(&repo, number, node_id.as_deref(), prev_upvoted)
                    .await
            },
            finish,
        )
        .detach();
    }

    fn refresh_projection(&mut self, cx: &mut Context<Self>) {
        let store = self.app_store.read(cx);
        if store.current_view() != ViewType::Launchpad {
            return;
        }
        let selected = &store.platform_filter.selected_platforms;
        if self.projection_key.as_ref().is_some_and(|key| {
            key.feed_gen == self.state.feed_gen
                && key.content_revision == self.state.content_revision
                && key.sort == self.state.sort_mode
                && &key.selected == selected
                && key.filter == self.state.filter
                && self.last_reported_counts.is_some()
        }) {
            return;
        }
        // Sample the recommendation clock when this projection changes, not on every paint.
        let (spotlight, recent, counts, unfiltered) =
            self.state.partitioned_views(selected, current_epoch_ms());
        self.projection_key = Some(FeedProjectionKey {
            feed_gen: self.state.feed_gen,
            content_revision: self.state.content_revision,
            sort: self.state.sort_mode,
            selected: selected.clone(),
            filter: self.state.filter.clone(),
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

    fn set_filter(&mut self, filter: LaunchpadFilter, cx: &mut Context<Self>) {
        if self.state.filter != filter {
            self.state.filter = filter;
            self.refresh_projection(cx);
            cx.notify();
        }
    }

    fn edit_filter(&mut self, edit: impl FnOnce(&mut LaunchpadFilter), cx: &mut Context<Self>) {
        let mut filter = self.state.filter.clone();
        edit(&mut filter);
        self.set_filter(filter, cx);
    }

    fn reset_filter(&mut self, cx: &mut Context<Self>) {
        self.set_filter(LaunchpadFilter::default(), cx);
        self.clear_search = true;
        cx.notify();
    }

    fn search_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let input = match &self.search_input {
            Some(input) => input.clone(),
            None => {
                let locale = self.app_store.read(cx).library.settings.language;
                let input = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(t(locale, "launchpad.filter.search"))
                });
                let changes = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let query = input.read(cx).value().to_string();
                        this.edit_filter(|filter| filter.query = query, cx);
                    }
                });
                self._subscriptions.push(changes);
                self.search_input = Some(input.clone());
                input
            }
        };
        if std::mem::take(&mut self.clear_search) && !input.read(cx).value().is_empty() {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        input
    }

    /// 页内筛选：左侧搜索框，右侧分类。
    fn render_toolbar(
        &mut self,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let input = self.search_input(window, cx);
        let filter = &self.state.filter;
        let searching = !filter.query.is_empty();
        let mut categories = vec![(
            "",
            t(locale, "launchpad.filter.all_categories").into(),
            None,
        )];
        categories.extend(LaunchpadCategoryKey::ALL.iter().map(|category| {
            let key = category.as_key();
            (key, localized_category_label(key, key, locale).into(), None)
        }));
        let active = LaunchpadCategoryKey::ALL
            .iter()
            .map(|category| category.as_key())
            .find(|key| *key == filter.category)
            .unwrap_or_default();
        let theme = YeziTheme::global(cx);
        div()
            .debug_selector(|| "launchpad-toolbar".into())
            .w_full()
            .mb(px(20.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div().w(theme.space(260.0)).max_w_full().child(
                    SettingsField::new(&input, t(locale, "launchpad.filter.search"))
                        .icon(YeziIcon::Search)
                        .full_width()
                        .when(searching, |field| {
                            field.action(
                                ActionButton::icon_only(
                                    "launchpad-search-clear",
                                    YeziIcon::X,
                                    t(locale, "launchpad.filter.clear_search"),
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.edit_filter(|filter| filter.query.clear(), cx);
                                        this.clear_search = true;
                                        if let Some(input) = &this.search_input {
                                            window.focus(&input.focus_handle(cx), cx);
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(SettingsSelect::new(
                        "launchpad-category-filter",
                        t(locale, "launchpad.filter.category"),
                        active,
                        categories,
                        cx.listener(|this, key: &&'static str, _, cx| {
                            this.edit_filter(|filter| filter.category = (*key).to_owned(), cx);
                        }),
                    )),
            )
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
        cx: &mut Context<Self>,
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

        let trigger = if primary {
            let theme = YeziTheme::global(cx);
            Button::new(id)
                .primary()
                .h(theme.space(28.0))
                .px(px(8.0))
                .text_size(theme.typography.sm)
                .icon(Icon::new(YeziIcon::Plus).size(px(13.0)))
                .label(t(locale, "launchpad.submit"))
        } else {
            fill_menu_trigger(id, YeziIcon::Plus, t(locale, "launchpad.submit"), cx)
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
        let project = cx.weak_entity();
        let discussion = cx.weak_entity();
        let handlers = LaunchpadCardHandlers {
            on_open: Rc::new(move |id, cx| {
                let _ = project.update(cx, |view, cx| view.open_entry(id, cx));
            }),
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

        let page_filtered = self.state.filter.is_active();
        let toolbar = (total_unfiltered > 0)
            .then(|| self.render_toolbar(locale, window, cx).into_any_element());

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let refresh_loading =
            self.state.loading || self.state.refreshing || self.state.has_pending_stars();
        let header_actions = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                ActionButton::icon_only(
                    "launchpad-refresh-btn",
                    YeziIcon::RefreshCw,
                    t(locale, "launchpad.refresh"),
                )
                .disabled(refresh_loading)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.load_feed(true, cx);
                })),
            )
            .child(submit_menu);
        let header = PageHeader::new(t(locale, "launchpad.title")).actions(header_actions);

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
        } else if page_filtered
            && !platform_empty
            && total_unfiltered > 0
            && spotlight.is_empty()
            && recent_items.is_empty()
        {
            FilterEmptyState::new(
                "launchpad-page-filter-reset",
                t(locale, "launchpad.filter.empty_title"),
                t(locale, "launchpad.filter.reset"),
                cx.listener(|this, _, _, cx| this.reset_filter(cx)),
            )
            .description(t(locale, "launchpad.filter.empty_desc"))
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
            let gap = theme.space(layout().card_gap);
            let scale = theme.ui_scale.factor();
            let spotlight_count = spotlight_cards.len();
            let recent_count = recent_items.len();
            let spotlight_grid = (!spotlight_cards.is_empty()).then(|| {
                CardGrid::new("launchpad-spotlight-grid", spotlight_cards, CardSize::Wide)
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
                        let mut row = div().w_full().flex().items_stretch().gap(gap);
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
                        row.when(start + columns < recent_count, |row| row.pb(gap))
                            .into_any_element()
                    },
                )
                .grid(CardSize::Wide, scale)
                .keyed(move |idx| normalize_id(&key_items.recent[idx].summary.core.id))
                .revision(projection.revision)
                .target_top(target)
                .variable_height()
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
            .children(toolbar)
            .child(body)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::launchpad_card::MakerHome;
    use super::*;
    use crate::theme;
    use yezi_core::launchpad::{LaunchpadEntry, LaunchpadMaker};
    use yezi_core::models::{AppCore, AppSummary};

    pub(super) type CardVoteStub = Box<
        dyn Fn(
            &str,
            u64,
            Option<&str>,
            bool,
        ) -> yezi_core::AppResult<yezi_core::launchpad::LaunchpadUpvoteResult>,
    >;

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
        // 只用键盘：视口外多建的一行要能接住 Tab，焦点不能在可见的几行里打转。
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

    pub(crate) fn make_feed(items: Vec<LaunchpadEntry>) -> LaunchpadFeedResponse {
        LaunchpadFeedResponse {
            spotlight: Vec::new(),
            items,
            discussions_repo: "yezi/discussions".to_string(),
            submit_issue_url: "https://github.com/issues/new".to_string(),
            submit_web_url: "https://yezi.dev/submit".to_string(),
            generated_at: None,
            cached_at: None,
            is_stale: false,
        }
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
            opened: Rc<Cell<usize>>,
            votes: Rc<Cell<usize>>,
        }

        impl Render for Cards {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let entry = make_entry("alice/tool", false, &["windows"]);
                let card = |section, preview_disabled| {
                    let votes = self.votes.clone();
                    let opened = self.opened.clone();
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
                            on_open: Rc::new(move |_, _| opened.set(opened.get() + 1)),
                            on_open_discussion: Rc::new(|_, _| panic!("unexpected discussion")),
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

        let opened = Rc::new(Cell::new(0));
        let votes = Rc::new(Cell::new(0));
        let (store, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                theme::init(cx);
                let store = AppStore::init(cx);

                let view = cx.new(|_| Cards {
                    store: store.clone(),
                    opened: opened.clone(),
                    votes: votes.clone(),
                });

                (store, Root::new(view, window, cx))
            });
        let mut vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        for key in ["tab", "enter", "space"] {
            press_card_key(&mut vcx, key);
        }
        assert_eq!(opened.get(), 2);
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
        assert_eq!(opened.get(), 2);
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
                            on_open: Rc::new(|_, _| {}),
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
                let selector = if route == 1 {
                    "app-icon-fallback-"
                } else {
                    selector
                };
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
    fn feed_state_keeps_pulse_node_id_and_drops_stale_gen() {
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
        let mut late = pulse.clone();
        late.discussion_repo = "old/forum".into();
        late.discussion_node_id = Some("D_old".into());
        late.stars = Some(42);
        state.apply_pulse_items(gen, &[late], &state.capture_mutation_versions(), |_| true);
        let row = state.entry("alice/tool-one").unwrap();
        assert_eq!(row.discussion_node_id, None);
        assert_eq!(row.discussion_upvotes, 7);
        assert_eq!(row.summary.core.stars, 42);
        assert!(
            state.apply_pulse_items(gen, &[pulse], &state.capture_mutation_versions(), |_| true)
        );
        let entry = &state.feed.as_ref().unwrap().items[0];
        assert_eq!(entry.discussion_node_id.as_deref(), Some("D_node"));
        assert_eq!(entry.discussion_upvotes, 9);
        let (_, rows, counts, _) =
            state.partitioned_views(&BTreeSet::from([PlatformId::Windows]), 0.);
        assert!(rows.is_empty());
        assert_eq!(counts.get(PlatformId::Other), 1);
    }

    #[gpui::test]
    fn issue24_launchpad_reentry_restarts_only_the_interrupted_pulse(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::app_runtime::build_tokio_runtime;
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
        let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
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
            assert_eq!(v.highlighted_id.as_deref(), Some("alice/tool-one"));
            assert!(v.focus_anchor_top.get().is_some());
            let gen = v.state.begin_load(true);
            v.feed_failed(gen, "offline".into(), cx);
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("launchpad-cache-notice").is_none());
        assert!(vcx.debug_bounds("launchpad-empty-retry").is_some());
        view.read_with(&vcx, |v, _| {
            assert!(v.highlighted_id.is_none() && v.state.feed.is_none());
            assert!(v.projection.spotlight.is_empty() && v.projection.recent.is_empty());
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

    /// 与核心、Tauri 共用的筛选样例。
    fn filter_feed(sample: &serde_json::Value) -> LaunchpadFeedResponse {
        let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
        let entries = sample["entries"].as_array().unwrap().iter().map(|raw| {
            let id = text(&raw["id"]);
            let pinned = raw["pinned"].as_bool().unwrap();
            let platforms: Vec<_> = raw["platforms"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap())
                .collect();
            let mut entry = make_entry(&id, pinned, &platforms);
            let core = &mut entry.summary.core;
            core.name = text(&raw["name"]);
            core.category = text(&raw["category"]);
            core.description = text(&raw["description"]);
            entry.maker_note = text(&raw["maker_note"]);
            entry.maker_note_en = None;
            entry.maker.login = text(&raw["maker"]);
            entry.maker.name = None;
            entry
        });
        let (spotlight, items) = entries.partition(|entry| entry.is_pinned);
        LaunchpadFeedResponse {
            spotlight,
            items,
            discussions_repo: "yezi/discussions".into(),
            submit_issue_url: String::new(),
            submit_web_url: String::new(),
            generated_at: None,
            cached_at: None,
            is_stale: false,
        }
    }

    fn open_view(
        cx: &mut gpui::TestAppContext,
    ) -> (
        Entity<AppStore>,
        Entity<LaunchpadView>,
        gpui::VisualTestContext,
    ) {
        use gpui_component::Root;

        let ((store, view), handle) =
            crate::window::test_window(cx, gpui::size(px(1200.), px(900.)), |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                theme::init(cx);
                let store = AppStore::init(cx);
                store.update(cx, |s, cx| s.navigate(ViewType::Launchpad, cx));
                let view = cx.new(|cx| LaunchpadView::new(store.clone(), cx));
                ((store, view.clone()), Root::new(view, window, cx))
            });
        let vcx = gpui::VisualTestContext::from_window(handle.into(), cx);
        (store, view, vcx)
    }

    fn draw(vcx: &mut gpui::VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    #[gpui::test]
    fn expired_memory_and_failed_refresh_do_not_reappear_on_reentry(cx: &mut gpui::TestAppContext) {
        let (store, view, mut vcx) = open_view(cx);
        let mut feed = make_feed(vec![make_entry("acme/old", false, &["windows"])]);
        feed.cached_at = Some(1);
        view.update(&mut vcx, |v, cx| v.set_test_feed(feed.clone(), cx));
        draw(&mut vcx);
        assert!(vcx.debug_bounds("lp-card-recent-acme/old").is_some());
        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Home, cx));
        draw(&mut vcx);
        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Launchpad, cx));
        draw(&mut vcx);
        assert!(vcx.debug_bounds("lp-card-recent-acme/old").is_none());
        view.update(&mut vcx, |v, cx| {
            assert!(v.state.feed.is_none() && v.projection.recent.is_empty());
            v.set_test_feed(feed, cx);
            let gen = v.state.begin_load(true);
            assert!(v.state.apply_feed_error(gen, "expired"));
            v.refresh_projection(cx);
            assert!(v.state.feed.is_none() && v.projection.recent.is_empty());
        });
    }

    #[gpui::test]
    fn compiled_card_votes_follow_rebound_threads_before_and_after_pulse(
        cx: &mut gpui::TestAppContext,
    ) {
        use yezi_core::launchpad::{
            parse_manifest, partition_spotlight_and_recent, sanitize_manifest, LaunchpadPulseItem,
            LaunchpadUpvoteResult, LaunchpadVoteMode,
        };
        let manifest = sanitize_manifest(
            parse_manifest(include_str!(
                "../../../../../tests/fixtures/launchpad-projects-feed.json"
            ))
            .unwrap(),
        );
        let (_, items) = partition_spotlight_and_recent(&manifest, 0);
        let (store, view, mut vcx) = open_view(cx);
        store.update(&mut vcx, |s, _| {
            s.library.oauth_user = Some(yezi_core::oauth::OAuthUser {
                login: "local".into(),
                avatar_url: String::new(),
                has_list_scope: false,
                has_org_scope: false,
                is_expired: false,
            });
        });
        let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
        for (id, selector, number, node) in [
            (
                "team/tool",
                "lp-upvote-recent-team/tool",
                1,
                Some("D_old_1"),
            ),
            (
                "gitlab:team/tool",
                "lp-upvote-recent-gitlab:team/tool",
                2,
                None,
            ),
            (
                "gitlab:team/sub/tool",
                "lp-upvote-recent-gitlab:team/sub/tool",
                3,
                None,
            ),
            (
                "gitlab:team/sub/group/tool",
                "lp-upvote-recent-gitlab:team/sub/group/tool",
                11,
                Some("D_11"),
            ),
        ] {
            let item = items
                .iter()
                .find(|e| e.summary.core.id == id)
                .unwrap()
                .clone();
            let repo = "superMC5657/yezi-launchpad";
            let live_id = node.map_or_else(|| format!("D_{number}"), str::to_owned);
            let record = calls.clone();
            let receipt = live_id.clone();
            view.update(&mut vcx, |v, cx| {
                v.test_vote = Some(Box::new(move |repo, number, node, upvoted| {
                    record.borrow_mut().push((
                        repo.to_owned(),
                        number,
                        node.map(str::to_owned),
                        upvoted,
                    ));
                    Ok(LaunchpadUpvoteResult {
                        subject_id: receipt.clone(),
                        upvote_count: if upvoted { 3 } else { 4 },
                        viewer_has_upvoted: !upvoted,
                        mode: LaunchpadVoteMode::Upvote,
                    })
                }));
                let mut old = item.clone();
                old.discussion_repo = "old/forum".into();
                old.discussion_number = 11;
                old.discussion_url.clear();
                old.discussion_node_id = Some("D_wrong".into());
                old.viewer_has_upvoted = true;
                v.set_test_feed(make_feed(vec![old]), cx);
                v.set_test_feed(make_feed(vec![item]), cx);
            });
            for step in 0..3 {
                if step != 0 {
                    view.update(&mut vcx, |v, cx| {
                        let result = if step == 1 {
                            Err(yezi_core::AppError::new("offline"))
                        } else {
                            Ok(vec![LaunchpadPulseItem {
                                id: id.into(),
                                discussion_repo: repo.into(),
                                discussion_number: number,
                                discussion_node_id: Some(live_id.clone()),
                                discussion_upvotes: Some(9),
                                viewer_has_upvoted: Some(true),
                                discussion_comments_count: Some(5),
                                comments_unavailable: false,
                                stars: None,
                                forks: None,
                                latest_version: None,
                                viewer_has_starred: None,
                            }])
                        };
                        v.finish_discussion_pulse(
                            v.state.feed_gen,
                            result,
                            &v.state.capture_mutation_versions(),
                            0,
                            cx,
                        );
                    });
                }
                draw(&mut vcx);
                let action = vcx.debug_bounds(selector).expect("visible vote control");
                vcx.simulate_click(action.center(), gpui::Modifiers::none());
                draw(&mut vcx);
                let expected = if step == 2 {
                    Some(live_id.clone())
                } else {
                    node.map(str::to_owned)
                };
                assert_eq!(
                    calls.take(),
                    [(repo.to_owned(), number, expected, step != 0)],
                    "{id} stage {step}"
                );
                view.read_with(&vcx, |v, _| {
                    let card = &v.projection.recent[0];
                    assert_eq!(
                        (card.discussion_repo.as_str(), card.discussion_number),
                        (repo, number)
                    );
                    assert_eq!(
                        (card.discussion_upvotes, card.viewer_has_upvoted),
                        if step == 0 { (4, true) } else { (3, false) }
                    );
                });
            }
        }
    }

    #[gpui::test]
    fn published_coordinates_control_discussion_targets(cx: &mut gpui::TestAppContext) {
        use yezi_core::launchpad::{
            parse_manifest, partition_spotlight_and_recent, sanitize_manifest,
        };
        let fixtures: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/launchpad-discussions.json"
        ))
        .unwrap();
        let (store, view, mut vcx) = open_view(cx);
        for sample in fixtures {
            let raw = serde_json::json!({"version":1,"items":[{
                "id":"acme/tool","name":"Tool","owner":"acme","repo":"tool","platforms":["windows"],
                "discussion_repo":sample["repo"],"discussion_number":sample["number"],"discussion_url":sample["url"],
                "discussion_node_id":"D_1"
            }]});
            let manifest = sanitize_manifest(parse_manifest(&raw.to_string()).unwrap());
            let (_, items) = partition_spotlight_and_recent(&manifest, 0);
            let bound = sample["bound"].as_bool().unwrap();
            let link = sample["link"].as_bool().unwrap();
            let item = &items[0];
            assert_eq!(
                item.discussion_url,
                if link {
                    sample["url"].as_str().unwrap()
                } else {
                    ""
                }
            );
            view.update(&mut vcx, |v, cx| {
                v.test_vote = Some(Box::new(|_, _, _, _| panic!("unexpected mutation")));
                v.set_test_feed(make_feed(items), cx);
            });
            draw(&mut vcx);
            for id in ["lp-upvote-recent-acme/tool", "lp-disc-recent-acme/tool"] {
                let button = vcx.debug_bounds(id).unwrap().center();
                if !bound {
                    vcx.simulate_click(button, gpui::Modifiers::none());
                    draw(&mut vcx);
                    store.read_with(&vcx, |s, _| {
                        assert!(s.navigation.top_modal().is_none(), "{sample}")
                    });
                }
            }
            let opened = view.read_with(&vcx, |v, _| v.opened_links.take());
            if !bound && link {
                assert_eq!(opened, [sample["url"].as_str().unwrap(); 2]);
            } else {
                assert!(opened.is_empty());
            }
            let target = if bound {
                "lp-disc-recent-acme/tool"
            } else {
                "lp-card-recent-acme/tool"
            };
            let button = vcx.debug_bounds(target).unwrap().center();
            vcx.simulate_click(button, gpui::Modifiers::none());
            draw(&mut vcx);
            store.update(&mut vcx, |s, cx| {
                match s.navigation.top_modal() {
                    Some(OpenModal::LaunchpadDiscussion {
                        discussion_repo,
                        discussion_number,
                        ..
                    }) if bound => {
                        assert_eq!(discussion_repo, sample["repo"].as_str().unwrap());
                        assert_eq!(*discussion_number, sample["number"].as_u64().unwrap());
                    }
                    Some(OpenModal::AppDetail { app_id, .. }) if !bound => {
                        assert_eq!(app_id, "acme/tool")
                    }
                    _ => panic!("unexpected project target: {sample}"),
                }
                s.close_top_modal(cx);
            });
        }
    }

    #[gpui::test]
    fn empty_manifest_still_resets_empty_device_scope(cx: &mut gpui::TestAppContext) {
        let (store, view, mut vcx) = open_view(cx);
        view.update(&mut vcx, |v, cx| {
            v.set_test_feed(make_feed(vec![]), cx);
            v.edit_filter(|f| f.query = "retained".into(), cx);
        });
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(BTreeSet::new(), cx)
        });
        draw(&mut vcx);
        let reset = vcx.debug_bounds("launchpad-filter-reset").unwrap().center();
        vcx.simulate_click(reset, gpui::Modifiers::none());
        draw(&mut vcx);
        assert_eq!(
            store.read_with(&vcx, |s, _| s.platform_filter.selected_platforms.len()),
            6
        );
        assert_eq!(
            view.read_with(&vcx, |v, _| v.state.filter.query.clone()),
            "retained"
        );
        assert!(vcx.debug_bounds("launchpad-filter-reset").is_none());
    }

    #[gpui::test]
    fn page_distribution_precedes_devices_and_empty_devices_reset_first(
        cx: &mut gpui::TestAppContext,
    ) {
        let sample: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/launchpad-filter.json"
        ))
        .unwrap();
        let (store, view, mut vcx) = open_view(cx);
        view.update(&mut vcx, |v, cx| v.set_test_feed(filter_feed(&sample), cx));
        draw(&mut vcx);
        let check = |vcx: &gpui::VisualTestContext, key: &str, pinned: usize, recent: usize| {
            let counts = store.read_with(vcx, |s, _| {
                s.platform_filter.view_platform_counts.unwrap().1
            });
            let actual = serde_json::json!({
                "windows": counts.windows, "macos": counts.macos, "linux": counts.linux,
                "android": counts.android, "ios": counts.ios, "other": counts.other,
            });
            assert_eq!(actual, sample["distribution"][key], "{key}");
            view.read_with(vcx, |v, _| {
                assert_eq!(
                    (v.projection.spotlight.len(), v.projection.recent.len()),
                    (pinned, recent)
                );
            });
        };
        check(&vcx, "all", 1, 2);
        assert!(vcx.debug_bounds("badge-1").is_some());
        assert!(vcx.debug_bounds("badge-2").is_some());
        view.update(&mut vcx, |v, cx| {
            v.edit_filter(|f| f.query = "acme".into(), cx)
        });
        draw(&mut vcx);
        check(&vcx, "acme", 1, 1);
        assert!(vcx.debug_bounds("lp-card-spotlight-acme/clip").is_some());
        assert!(vcx.debug_bounds("lp-card-recent-acme/notes").is_some());
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms([PlatformId::Linux].into(), cx)
        });
        draw(&mut vcx);
        check(&vcx, "acme", 1, 0);
        assert!(vcx.debug_bounds("badge-0").is_some());
        assert!(vcx.debug_bounds("lp-card-recent-acme/notes").is_none());
        view.update(&mut vcx, |v, cx| {
            v.state.sort_mode = LaunchpadSortMode::Discussions;
            v.refresh_projection(cx);
        });
        check(&vcx, "acme", 1, 0);
        let filter = LaunchpadFilter {
            query: "acme".into(),
            category: "system".into(),
        };
        view.update(&mut vcx, |v, cx| v.set_filter(filter.clone(), cx));
        store.update(&mut vcx, |s, cx| {
            s.set_selected_platforms(BTreeSet::new(), cx)
        });
        draw(&mut vcx);
        check(&vcx, "clip", 0, 0);
        let reset = vcx.debug_bounds("launchpad-filter-reset").unwrap().center();
        vcx.simulate_click(reset, gpui::Modifiers::none());
        draw(&mut vcx);
        check(&vcx, "clip", 1, 0);
        assert_eq!(
            store.read_with(&vcx, |s, _| s.platform_filter.selected_platforms.len()),
            6
        );
        assert_eq!(view.read_with(&vcx, |v, _| v.state.filter.clone()), filter);
        view.update(&mut vcx, |v, cx| {
            v.edit_filter(|f| f.query = "missing".into(), cx)
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("launchpad-page-filter-reset").is_some());
        assert_eq!(
            view.read_with(&vcx, |v, _| v.last_reported_counts),
            Some(PlatformCounts::default())
        );
        store.update(&mut vcx, |s, cx| s.navigate(ViewType::Trends, cx));
        draw(&mut vcx);
        assert!(store.read_with(&vcx, |s, _| s
            .platform_filter
            .view_platform_counts
            .is_none()));
    }

    #[gpui::test]
    fn page_filter_covers_pinned_and_recent_items_and_can_be_reset(cx: &mut gpui::TestAppContext) {
        use gpui::Modifiers;

        let sample: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/launchpad-filter.json"
        ))
        .unwrap();
        let (_store, view, mut vcx) = open_view(cx);
        view.update(&mut vcx, |v, cx| v.set_test_feed(filter_feed(&sample), cx));
        draw(&mut vcx);

        let shown = |view: &Entity<LaunchpadView>, vcx: &gpui::VisualTestContext| {
            view.read_with(vcx, |v, _| {
                let projection = &v.projection;
                let mut ids: Vec<String> = projection
                    .spotlight
                    .iter()
                    .chain(projection.recent.iter())
                    .map(|entry| entry.summary.core.id.clone())
                    .collect();
                ids.sort();
                ids
            })
        };
        for case in sample["cases"].as_array().unwrap() {
            let filter = LaunchpadFilter {
                query: case["query"].as_str().unwrap_or_default().into(),
                category: case["category"].as_str().unwrap_or_default().into(),
            };
            view.update(&mut vcx, |v, cx| v.set_filter(filter, cx));
            let mut expect: Vec<String> = case["expect"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_str().unwrap().to_owned())
                .collect();
            expect.sort();
            assert_eq!(shown(&view, &vcx), expect, "{}", case["name"]);
        }

        view.update(&mut vcx, |v, cx| v.reset_filter(cx));
        draw(&mut vcx);
        let input = view.read_with(&vcx, |v, _| v.search_input.clone().unwrap());
        vcx.update(|window, cx| {
            input.update(cx, |input, cx| input.replace_all("unmatched", window, cx));
        });
        draw(&mut vcx);
        assert!(shown(&view, &vcx).is_empty());
        assert!(vcx.debug_bounds("launchpad-filter-reset").is_none());
        let reset = vcx
            .debug_bounds("launchpad-page-filter-reset")
            .unwrap()
            .center();
        vcx.simulate_click(reset, Modifiers::none());
        draw(&mut vcx);
        assert_eq!(shown(&view, &vcx).len(), 3);
        input.read_with(&vcx, |input, _| assert_eq!(input.value().as_ref(), ""));
    }

    #[gpui::test]
    fn deep_links_and_cards_open_the_same_project(cx: &mut gpui::TestAppContext) {
        let sample: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tests/fixtures/launchpad-filter.json"
        ))
        .unwrap();
        let mut feed = filter_feed(&sample);
        for entry in &mut feed.items {
            entry.discussion_number = 0;
        }
        let (store, view, mut vcx) = open_view(cx);
        store.update(&mut vcx, |s, cx| s.open_launchpad_item("beta/unlisted", cx));
        view.update(&mut vcx, |v, cx| {
            v.state.filter.query = "nothing".into();
            v.set_test_feed(feed, cx);
        });
        draw(&mut vcx);
        let top = |vcx: &gpui::VisualTestContext| {
            store.read_with(vcx, |s, _| s.navigation.top_modal().cloned())
        };
        assert!(
            matches!(top(&vcx), Some(OpenModal::AppDetail { ref app_id, .. }) if app_id == "beta/unlisted"),
            "a project missing from the feed opens its app detail"
        );
        view.read_with(&vcx, |v, _| {
            assert!(v.highlighted_id.is_none());
            assert!(!v.state.filter.is_active());
        });
        store.update(&mut vcx, |s, cx| s.close_top_modal(cx));

        for (id, has_page) in [
            ("acme/clip", true),
            ("acme/notes", false),
            ("beta/term", false),
        ] {
            view.update(&mut vcx, |v, cx| v.open_entry(id, cx));
            let by_card = top(&vcx).unwrap();
            assert_eq!(
                matches!(by_card, OpenModal::LaunchpadDiscussion { app_id: Some(ref app), .. } if app == id),
                has_page,
                "{id}"
            );
            store.update(&mut vcx, |s, cx| s.close_top_modal(cx));
            assert!(top(&vcx).is_none());
            store.update(&mut vcx, |s, cx| s.open_launchpad_item(id, cx));
            draw(&mut vcx);
            assert_eq!(top(&vcx), Some(by_card), "{id}");
            view.read_with(&vcx, |v, _| {
                assert_eq!(v.highlighted_id.as_deref(), Some(id));
            });
            store.update(&mut vcx, |s, cx| s.close_top_modal(cx));
        }

        // 没有绑定讨论时，讨论入口不会打开空的讨论。
        view.update(&mut vcx, |v, cx| v.open_discussion("beta/term", cx));
        assert!(top(&vcx).is_none());
    }

    #[gpui::test]
    fn pending_project_focus_expires_on_leave_or_plain_navigation(cx: &mut gpui::TestAppContext) {
        let (store, view, mut vcx) = open_view(cx);
        let feed = || make_feed(vec![make_entry("acme/clip", false, &["windows"])]);
        for mode in ["return-before", "return-after", "cancel"] {
            let old = view.update(&mut vcx, |v, _| {
                v.state.feed = None;
                v.state.begin_load(false)
            });
            store.update(&mut vcx, |s, cx| s.open_launchpad_item("acme/clip", cx));
            draw(&mut vcx);
            if mode != "cancel" {
                store.update(&mut vcx, |s, cx| s.navigate(ViewType::Home, cx));
                draw(&mut vcx);
            }
            if mode == "return-after" {
                view.update(&mut vcx, |v, _| {
                    assert!(!v.state.apply_feed_response(old, feed()))
                });
            }
            store.update(&mut vcx, |s, cx| s.navigate(ViewType::Launchpad, cx));
            draw(&mut vcx);
            view.update(&mut vcx, |v, cx| {
                v.edit_filter(|f| f.query = "keep".into(), cx);
                if mode == "return-before" {
                    assert!(!v.state.apply_feed_response(old, feed()));
                }
                v.set_test_feed(feed(), cx);
            });
            draw(&mut vcx);
            assert!(
                store.read_with(&vcx, |s, _| s.navigation.top_modal().is_none()),
                "{mode}"
            );
            assert_eq!(
                view.read_with(&vcx, |v, _| v.state.filter.query.clone()),
                "keep"
            );
            assert!(store.read_with(&vcx, |s, _| s.navigation.launchpad_focus_id.is_none()));
        }
    }

    #[gpui::test]
    fn modal_deep_links_supersede_pending_projects_even_when_feed_fails(
        cx: &mut gpui::TestAppContext,
    ) {
        let (store, view, mut vcx) = open_view(cx);
        let router =
            vcx.update(|_, cx| crate::deeplink_router::DeepLinkRouter::init(cx, store.clone()));
        for url in [
            "yezi://app/b/current",
            "yezi://developer/octocat",
            "yezi://collection?title=Pack&ids=b/current,b/other",
            "yezi://install/b/current",
        ] {
            for offline in [false, true] {
                store.update(&mut vcx, |s, _| s.navigation.close_all_modals());
                let gen = view.update(&mut vcx, |v, _| {
                    v.state.feed = None;
                    v.state.begin_load(false)
                });
                router.update(&mut vcx, |r, cx| {
                    r.dispatch_raw_url("yezi://launchpad/a/old", cx)
                });
                draw(&mut vcx);
                store.read_with(&vcx, |s, _| {
                    assert_eq!(s.navigation.launchpad_focus_id.as_deref(), Some("a/old"));
                });
                router.update(&mut vcx, |r, cx| r.dispatch_raw_url(url, cx));
                let expected = store.read_with(&vcx, |s, _| s.navigation.modal_stack.clone());
                assert!(!expected.is_empty(), "{url}");
                view.update(&mut vcx, |v, cx| {
                    if offline {
                        v.feed_failed(gen, "offline".into(), cx);
                    } else {
                        v.set_test_feed(make_feed(vec![make_entry("a/old", false, &[])]), cx);
                    }
                });
                draw(&mut vcx);
                store.read_with(&vcx, |s, _| {
                    assert_eq!(
                        s.navigation.modal_stack, expected,
                        "{url} offline={offline}"
                    );
                    assert!(s.navigation.launchpad_focus_id.is_none());
                });
            }
        }
    }

    #[gpui::test]
    fn install_queue_supersedes_focus_but_unknown_view_does_not(cx: &mut gpui::TestAppContext) {
        let (store, view, mut vcx) = open_view(cx);
        let router =
            vcx.update(|_, cx| crate::deeplink_router::DeepLinkRouter::init(cx, store.clone()));
        for gate in [false, true] {
            for offline in [false, true] {
                let gen = view.update(&mut vcx, |v, _| {
                    v.state.feed = None;
                    v.state.begin_load(false)
                });
                store.update(&mut vcx, |s, cx| s.open_launchpad_item("a/old", cx));
                draw(&mut vcx);
                if gate {
                    store.update(&mut vcx, |s, cx| s.show_fixture_install_gate(cx));
                } else {
                    router.update(&mut vcx, |r, cx| {
                        r.dispatch_raw_url("yezi://view/unknown", cx)
                    });
                }
                assert_eq!(
                    store.read_with(&vcx, |s, _| s.navigation.launchpad_focus_id.is_some()),
                    !gate
                );
                view.update(&mut vcx, |v, cx| {
                    if offline {
                        v.feed_failed(gen, "offline".into(), cx);
                    } else {
                        v.set_test_feed(make_feed(vec![make_entry("a/old", false, &[])]), cx);
                    }
                });
                draw(&mut vcx);
                store.update(&mut vcx, |s, cx| {
                    assert_eq!(s.navigation.modal_stack.len(), 1);
                    match s.navigation.top_modal().unwrap() {
                        OpenModal::InstallConfirm(_) if gate => {}
                        OpenModal::AppDetail { app_id, .. } if !gate && offline => {
                            assert_eq!(app_id, "a/old")
                        }
                        OpenModal::LaunchpadDiscussion {
                            app_id: Some(id), ..
                        } if !gate && !offline => assert_eq!(id, "a/old"),
                        other => panic!("unexpected {other:?}"),
                    }
                    s.close_top_modal(cx);
                    s.navigate(ViewType::Home, cx);
                });
                draw(&mut vcx);
                store.update(&mut vcx, |s, cx| s.navigate(ViewType::Launchpad, cx));
                draw(&mut vcx);
                assert!(store.read_with(&vcx, |s, _| s.navigation.top_modal().is_none()));
            }
        }
    }

    #[gpui::test]
    fn only_the_latest_project_focus_is_consumed_once(cx: &mut gpui::TestAppContext) {
        let (store, view, mut vcx) = open_view(cx);
        let old = view.update(&mut vcx, |v, _| v.state.begin_load(false));
        for id in ["a/old", "b/current", "b/current"] {
            store.update(&mut vcx, |s, cx| s.open_launchpad_item(id, cx));
        }
        view.update(&mut vcx, |v, cx| {
            v.set_test_feed(
                make_feed(vec![make_entry("b/current", false, &["linux"])]),
                cx,
            );
            assert!(!v
                .state
                .apply_feed_response(old, make_feed(vec![make_entry("a/old", false, &[])])));
            v.sync_active_feed(cx);
        });
        draw(&mut vcx);
        store.read_with(&vcx, |s, _| {
            assert!(s.navigation.launchpad_focus_id.is_none());
            assert_eq!(s.navigation.modal_stack.len(), 1);
            assert!(matches!(s.navigation.top_modal(),
                Some(OpenModal::LaunchpadDiscussion { app_id: Some(id), .. }) if id == "b/current"));
        });
    }

    #[gpui::test]
    fn a_deep_link_still_opens_something_when_the_feed_is_unavailable(
        cx: &mut gpui::TestAppContext,
    ) {
        let (store, view, mut vcx) = open_view(cx);
        store.update(&mut vcx, |s, cx| s.open_launchpad_item("acme/clip", cx));
        draw(&mut vcx);
        view.update(&mut vcx, |v, cx| {
            let gen = v.state.begin_load(false);
            v.state.apply_feed_error(gen, "offline");
            v.sync_active_feed(cx);
        });
        assert!(matches!(
            store.read_with(&vcx, |s, _| s.navigation.top_modal().cloned()),
            Some(OpenModal::AppDetail { ref app_id, .. }) if app_id == "acme/clip"
        ));
        store.update(&mut vcx, |s, cx| s.close_top_modal(cx));
        view.update(&mut vcx, |v, cx| {
            v.set_test_feed(make_feed(vec![make_entry("acme/clip", false, &[])]), cx);
        });
        draw(&mut vcx);
        assert!(store.read_with(&vcx, |s, _| s.navigation.top_modal().is_none()));
    }

    #[test]
    fn makers_open_on_the_platform_they_publish_from() {
        let mut entry = make_entry("alice/tool", false, &[]);
        assert_eq!(MakerHome::of(&entry), MakerHome::Profile("alice".into()));
        entry.summary.core.forge = Some("codeberg".into());
        entry.maker.html_url = "https://codeberg.org/alice".into();
        assert_eq!(
            MakerHome::of(&entry),
            MakerHome::External("https://codeberg.org/alice".into())
        );
    }
}
