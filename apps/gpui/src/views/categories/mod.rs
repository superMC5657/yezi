//! 分类浏览视图（`CategoriesView`）：10 大官方功能分类大厅与单分类分页子页。

use crate::app_runtime::{spawn_core, TaskSlot, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppCard, AppIconFrame, AppIconFrameSize, AppRowList, CardGrid, CountBadge, FilterEmptyState,
    PageHeader,
};
use crate::i18n::{t, Locale};
use crate::stores::selectors::count_platform_rows;
use crate::stores::{AppEvent, AppStore, PlatformCounts, ViewType};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::{RouteCandidates, RouteChange, ViewRoute};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, App, Context, Entity,
    InteractiveElement as _, IntoElement, ListSizingBehavior, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use yezi_core::config::CardSize;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

mod model;
mod view;

#[cfg(test)]
mod tests;

pub use model::*;

pub struct CategoriesView {
    page_read: TaskSlot,
    app_store: Entity<AppStore>,
    selected_category: Option<String>,
    paged_ids: Vec<String>,
    has_more: bool,
    loading: bool,
    error: bool,
    matched_ids: Option<Vec<String>>,
    next_page: u32,
    gen_seq: u64,
    candidates: RouteCandidates,
    last_reported_counts: Option<Option<PlatformCounts>>,
    _subscriptions: Vec<Subscription>,
}

impl CategoriesView {
    pub fn new(app_store: Entity<AppStore>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sub_store = cx.observe(&app_store, |this, _, cx| {
            crate::frame_trace::count("observe.categories");
            this.sync_route(cx);
        });
        let sub_ev = cx.subscribe(&app_store, |this, _, event: &AppEvent, cx| match event {
            AppEvent::ViewNearBottom { view } if *view == ViewType::Categories => {
                this.on_near_bottom(cx);
            }
            _ => {}
        });

        let mut view = Self {
            page_read: TaskSlot::default(),
            app_store,
            selected_category: None,
            paged_ids: Vec::new(),
            has_more: false,
            loading: false,
            error: false,
            matched_ids: None,
            next_page: 2,
            gen_seq: 0,
            candidates: RouteCandidates::default(),
            last_reported_counts: None,
            _subscriptions: vec![sub_store, sub_ev],
        };

        view.sync_route(cx);
        view
    }

    #[cfg(test)]
    pub(crate) fn seed_rows(&mut self, ids: Vec<String>) {
        self.selected_category = Some("developer".to_owned());
        self.paged_ids = ids;
        self.error = false;
        self.loading = false;
    }

    pub fn selected_category(&self) -> Option<&str> {
        self.selected_category.as_deref()
    }

    pub fn select_category(&mut self, category: Option<String>, cx: &mut Context<Self>) {
        if self.app_store.read(cx).current_view() != ViewType::Categories {
            return;
        }
        let normalized = category
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty());
        if self.selected_category == normalized {
            // 同分类重入（如离页后经 `category_focus` 再次进入）：侧栏计数槽可能已被其他视图覆盖。
            self.sync_sidebar_counts(cx);
            return;
        }
        self.selected_category = normalized;
        if self.selected_category.is_some() {
            self.reset_and_fetch(cx);
        } else {
            self.reset_to_hall_state();
            self.sync_sidebar_counts(cx);
            self.queue_visible_icons(cx);
            cx.notify();
        }
    }

    /// 清空单分类分页态并作废在途请求，回到大厅。
    fn reset_to_hall_state(&mut self) {
        self.page_read.cancel();
        self.selected_category = None;
        self.gen_seq = self.gen_seq.wrapping_add(1);
        self.paged_ids.clear();
        self.matched_ids = None;
        self.next_page = 2;
        self.has_more = false;
        self.loading = false;
        self.error = false;
    }

    pub fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.selected_category.is_none() || self.loading || !self.has_more {
            return;
        }
        let page = self.next_page.max(2);
        self.request_page(page, self.gen_seq, cx);
    }

    pub fn retry(&mut self, cx: &mut Context<Self>) {
        if self.selected_category.is_none() || self.loading {
            return;
        }
        let page = if self.paged_ids.is_empty() {
            1
        } else {
            self.next_page.max(2)
        };
        self.request_page(page, self.gen_seq, cx);
    }

    pub fn on_near_bottom(&mut self, cx: &mut Context<Self>) {
        if self.selected_category.is_some() && !self.loading && !self.error && self.has_more {
            self.load_more(cx);
        }
    }

    fn reset_and_fetch(&mut self, cx: &mut Context<Self>) {
        self.gen_seq = self.gen_seq.wrapping_add(1);
        let gen = self.gen_seq;
        self.paged_ids.clear();
        self.matched_ids = None;
        self.next_page = 2;
        self.has_more = false;
        self.error = false;
        self.sync_sidebar_counts(cx);
        if self.selected_category.is_some() {
            self.request_page(1, gen, cx);
        }
    }

    fn request_page(&mut self, page: u32, gen: u64, cx: &mut Context<Self>) {
        if ViewRoute::from_store(self.app_store.read(cx)) != ViewRoute::Categories {
            return;
        }
        crate::frame_trace::count("request.categories");
        let Some(cat) = self.selected_category.clone() else {
            return;
        };
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            self.loading = false;
            cx.notify();
            return;
        };
        let allowed_ids = self
            .app_store
            .read(cx)
            .allowed_catalog_ids()
            .as_ref()
            .clone();
        self.loading = true;
        self.error = false;
        cx.notify();
        let task = spawn_core(
            cx,
            async move {
                core.catalog().get_category_apps(
                    &cat,
                    Some(page),
                    Some(CATEGORY_APPS_PER_PAGE),
                    Some(allowed_ids),
                )
            },
            move |this, res, cx| {
                if this.gen_seq != gen
                    || ViewRoute::from_store(this.app_store.read(cx)) != ViewRoute::Categories
                {
                    return;
                }
                this.loading = false;
                match res {
                    Ok(feed) => {
                        let mut seen: HashSet<String> = this.paged_ids.iter().cloned().collect();
                        for item in &feed.items {
                            let key = canonical_lookup_id(&item.core.id);
                            if seen.insert(key.clone()) {
                                this.paged_ids.push(key);
                            }
                        }
                        if let Some(m) = feed.matched_ids {
                            this.matched_ids = Some(m);
                        }
                        if page >= this.next_page {
                            this.next_page = page + 1;
                        }
                        this.has_more = feed.has_more;
                        this.error = false;
                        this.sync_sidebar_counts(cx);
                        this.queue_visible_icons(cx);
                    }
                    Err(_) => {
                        this.error = true;
                    }
                }
                cx.notify();
            },
        );
        self.page_read.replace(task);
    }

    fn sync_sidebar_counts(&mut self, cx: &mut Context<Self>) {
        let next_counts: Option<PlatformCounts> = if let Some(cat) = &self.selected_category {
            let s = self.app_store.read(cx);
            let matched_set: Option<HashSet<String>> = self
                .matched_ids
                .as_deref()
                .map(|matched| matched.iter().map(|id| canonical_lookup_id(id)).collect());
            let rows = s.catalog.full_merged_catalog_apps.iter().filter(|row| {
                if let Some(matched) = &matched_set {
                    matched.contains(&canonical_lookup_id(&row.core.id))
                } else {
                    match_category(row, cat)
                }
            });
            Some(count_platform_rows(
                rows.map(|row| (row.core.id.as_str(), row.core.platforms.as_slice())),
                &s.platform_filter.resolved_other_ids,
            ))
        } else {
            None
        };

        if self.last_reported_counts != Some(next_counts) {
            self.last_reported_counts = Some(next_counts);
            self.app_store.update(cx, |s, cx| {
                s.report_view_platform_counts(ViewType::Categories, next_counts, cx);
            });
        }
    }

    fn queue_visible_icons(&self, cx: &mut App) {
        crate::frame_trace::count("preheat.categories");
        let s = self.app_store.read(cx);
        let Some(icon_store) = s.icon_store() else {
            return;
        };
        let to_queue: Vec<(String, String)> = if self.selected_category.is_some() {
            self.paged_ids
                .iter()
                .filter_map(|id| self.candidates.lookup(s, id))
                .filter(|a| !a.core.icon.trim().is_empty())
                .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
                .collect()
        } else {
            let filter = &s.platform_filter;
            let stats = s.catalog.category_stats(
                &CATEGORY_KEYS,
                &filter.selected_platforms,
                &filter.resolved_other_ids,
            );
            (0..CATEGORY_KEYS.len())
                .flat_map(|i| stats.preview(i))
                .filter_map(|&index| s.catalog.full_merged_catalog_apps.get(index))
                .filter(|a| !a.core.icon.trim().is_empty())
                .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
                .collect()
        };
        if to_queue.is_empty() {
            return;
        }
        icon_store.update(cx, |ic, cx| ic.queue_row_icons(&to_queue, cx));
    }

    fn sync_route(&mut self, cx: &mut Context<Self>) {
        let store = self.app_store.read(cx);
        let change = self.candidates.sync(ViewRoute::Categories, store);
        match change {
            RouteChange::Inactive => return,
            RouteChange::Left => {
                self.last_reported_counts = None;
                self.reset_to_hall_state();
                return;
            }
            RouteChange::CountsChanged if store.navigation.category_focus.is_none() => {
                self.sync_sidebar_counts(cx);
                return;
            }
            RouteChange::Unchanged if store.navigation.category_focus.is_none() => return,
            _ => {}
        }
        if store.navigation.category_focus.is_some() {
            let focus = self
                .app_store
                .update(cx, |s, _| s.navigation.category_focus.take());
            if focus != self.selected_category
                || matches!(change, RouteChange::Unchanged | RouteChange::CountsChanged)
            {
                self.select_category(focus, cx);
                return;
            }
        }
        if self.selected_category.is_some() {
            self.reset_and_fetch(cx);
        } else {
            self.sync_sidebar_counts(cx);
            self.queue_visible_icons(cx);
            cx.notify();
        }
    }

    /// 计算当前分类在当前平台筛选下的精确总数（与大厅卡片角标和后端 `res.total` 同源）。
    pub fn current_category_count(&self, cx: &App) -> usize {
        let Some(cat) = &self.selected_category else {
            return 0;
        };
        let filtered = self.app_store.read(cx).catalog_platform_filtered_apps();
        filtered.iter().filter(|a| match_category(a, cat)).count()
    }
}
