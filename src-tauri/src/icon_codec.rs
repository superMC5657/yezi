//! Tauri WebView 图标路径适配：将 `yezi-core` 产出的本地磁盘绝对路径编码为 `data:` URI，
//! 满足 `tauri.conf.json` 的 `img-src 'self' asset: data: blob:` CSP 契约，保持 Web 前端零改动。

use serde::{Deserialize, Serialize};
use std::path::Path;
use yezi_core::icons::{path_to_data_uri, IconCycleResult as CoreIconCycleResult};
use yezi_core::launchpad::LaunchpadFeedResponse;
use yezi_core::models::{AppDetail, AppSummary, HydratedRepoCard, StarredPageResult, UpdateItem};
use yezi_core::recommend::FeaturedPage;
use yezi_core::services::{
    ConfirmedIcon, FeedPage, OnlineSearchResult, RecentlyViewedApp, SimilarAppsResponse,
};

/// Tauri Web 前端契约兼容的图标轮换结构（`url` 为 `data:` URI，空串表示回退占位）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TauriIconCycleResult {
    pub url: String,
    pub remote_url: String,
    pub level: i32,
    pub source: String,
    pub is_fallback: bool,
    pub total_levels: usize,
    pub is_cataloged: bool,
}

impl From<CoreIconCycleResult> for TauriIconCycleResult {
    fn from(core: CoreIconCycleResult) -> Self {
        let url = core
            .path
            .as_deref()
            .and_then(path_to_data_uri)
            .unwrap_or_default();
        Self {
            url,
            remote_url: core.remote_url,
            level: core.level,
            source: core.source,
            is_fallback: core.is_fallback,
            total_levels: core.total_levels,
            is_cataloged: core.is_cataloged,
        }
    }
}

/// 若字符串为本地绝对文件路径，则转为 `data:` URI；远端 URL / 既有 `data:` URI / 空串原样保留。
pub fn adapt_icon_str(icon: &mut String) {
    let trimmed = icon.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("data:")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
    {
        return;
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        if let Some(uri) = path_to_data_uri(path) {
            *icon = uri;
        }
    }
}

pub fn adapt_opt_icon(icon: &mut Option<String>) {
    if let Some(ref mut s) = icon {
        adapt_icon_str(s);
    }
}

pub fn adapt_summary(app: &mut AppSummary) {
    adapt_icon_str(&mut app.core.icon);
}

pub fn adapt_summaries(apps: &mut [AppSummary]) {
    for app in apps {
        adapt_summary(app);
    }
}

pub fn adapt_detail(detail: &mut AppDetail) {
    adapt_icon_str(&mut detail.core.icon);
}

pub fn adapt_repo_card(card: &mut HydratedRepoCard) {
    adapt_summary(&mut card.summary);
}

pub fn adapt_feed_page(page: &mut FeedPage) {
    adapt_summaries(&mut page.items);
}

pub fn adapt_online_search(res: &mut OnlineSearchResult) {
    adapt_summaries(&mut res.rows);
}

pub fn adapt_starred_page(res: &mut StarredPageResult) {
    adapt_summaries(&mut res.rows);
}

pub fn adapt_featured_page(page: &mut FeaturedPage) {
    for pick in &mut page.hero {
        adapt_summary(&mut pick.app);
    }
    for shelf in &mut page.shelves {
        for pick in &mut shelf.items {
            adapt_summary(&mut pick.app);
        }
    }
}

pub fn adapt_similar_apps(res: &mut SimilarAppsResponse) {
    for item in &mut res.items {
        adapt_summary(&mut item.app);
    }
}

pub fn adapt_launchpad_feed(res: &mut LaunchpadFeedResponse) {
    for entry in &mut res.spotlight {
        adapt_summary(&mut entry.summary);
    }
    for entry in &mut res.items {
        adapt_summary(&mut entry.summary);
    }
}

pub fn adapt_recently_viewed(items: &mut [RecentlyViewedApp]) {
    for item in items {
        adapt_summary(&mut item.summary);
    }
}

pub fn adapt_update_item(item: &mut UpdateItem) {
    adapt_opt_icon(&mut item.icon);
}

pub fn adapt_update_items(items: &mut [UpdateItem]) {
    for item in items {
        adapt_update_item(item);
    }
}

pub fn confirmed_icon_to_string(icon: ConfirmedIcon) -> Option<String> {
    match icon {
        ConfirmedIcon::LocalPath(p) => path_to_data_uri(&p),
        ConfirmedIcon::RemoteUrl(url) => Some(url),
    }
}
