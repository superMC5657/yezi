//! Tauri WebView 图标与资产路径适配：将 `yezi-core` 产出的本地磁盘绝对路径编码为 `data:` URI，
//! 满足 `tauri.conf.json` 的 `img-src 'self' asset: data: blob:` CSP 契约，保持 Web 前端零改动。
//! 严格限制仅允许读取指定白名单目录（`icons_dir` / `cache_dir`）内的合法图片文件，杜绝任意路径读取面。

use serde::{Deserialize, Serialize};
use std::path::Path;
use yezi_core::icons::{
    detect_image_mime, is_valid_image, IconCycleResult as CoreIconCycleResult,
};
use yezi_core::launchpad::LaunchpadFeedResponse;
use yezi_core::models::{AppDetail, AppSummary, HydratedRepoCard, StarredPageResult, UpdateItem};
use yezi_core::recommend::FeaturedPage;
use yezi_core::services::{
    ConfirmedIcon, FeedPage, OnlineSearchResult, RecentlyViewedApp, SimilarAppsResponse,
};

/// 仅当 `path` 严格位于 `allowed_dir` 内部且为有效图片文件时，编码为 `data:<mime>;base64,...` URI。
pub fn path_to_data_uri_in_dir(path: &Path, allowed_dir: &Path) -> Option<String> {
    use base64::Engine as _;
    let canon_dir = std::fs::canonicalize(allowed_dir).ok()?;
    let canon_path = std::fs::canonicalize(path).ok()?;
    if !canon_path.starts_with(&canon_dir) || !canon_path.is_file() {
        return None;
    }
    let bytes = std::fs::read(&canon_path).ok()?;
    if bytes.is_empty() || !is_valid_image(&bytes) {
        return None;
    }
    let mime = detect_image_mime(&bytes);
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{mime};base64,{b64}"))
}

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

impl TauriIconCycleResult {
    pub fn from_core(core: CoreIconCycleResult, icons_dir: &Path) -> Self {
        let url = core
            .path
            .as_deref()
            .and_then(|p| path_to_data_uri_in_dir(p, icons_dir))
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

/// 若字符串为位于 `icons_dir` 内的本地绝对文件路径，则转为 `data:` URI；
/// 远端 URL / 既有 `data:` URI / 空串 / 目录外路径原样保留（不越界读取磁盘）。
pub fn adapt_icon_str(icon: &mut String, icons_dir: &Path) {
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
        if let Some(uri) = path_to_data_uri_in_dir(path, icons_dir) {
            *icon = uri;
        }
    }
}

pub fn adapt_opt_icon(icon: &mut Option<String>, icons_dir: &Path) {
    if let Some(ref mut s) = icon {
        adapt_icon_str(s, icons_dir);
    }
}

pub fn adapt_summary(app: &mut AppSummary, icons_dir: &Path) {
    adapt_icon_str(&mut app.core.icon, icons_dir);
}

pub fn adapt_summaries(apps: &mut [AppSummary], icons_dir: &Path) {
    for app in apps {
        adapt_summary(app, icons_dir);
    }
}

pub fn adapt_detail(detail: &mut AppDetail, icons_dir: &Path) {
    adapt_icon_str(&mut detail.core.icon, icons_dir);
}

pub fn adapt_repo_card(card: &mut HydratedRepoCard, icons_dir: &Path) {
    adapt_summary(&mut card.summary, icons_dir);
}

pub fn adapt_feed_page(page: &mut FeedPage, icons_dir: &Path) {
    adapt_summaries(&mut page.items, icons_dir);
}

pub fn adapt_online_search(res: &mut OnlineSearchResult, icons_dir: &Path) {
    adapt_summaries(&mut res.rows, icons_dir);
}

pub fn adapt_starred_page(res: &mut StarredPageResult, icons_dir: &Path) {
    adapt_summaries(&mut res.rows, icons_dir);
}

pub fn adapt_featured_page(page: &mut FeaturedPage, icons_dir: &Path) {
    for pick in &mut page.hero {
        adapt_summary(&mut pick.app, icons_dir);
    }
    for shelf in &mut page.shelves {
        for pick in &mut shelf.items {
            adapt_summary(&mut pick.app, icons_dir);
        }
    }
}

pub fn adapt_similar_apps(res: &mut SimilarAppsResponse, icons_dir: &Path) {
    for item in &mut res.items {
        adapt_summary(&mut item.app, icons_dir);
    }
}

pub fn adapt_launchpad_feed(res: &mut LaunchpadFeedResponse, icons_dir: &Path) {
    for entry in &mut res.spotlight {
        adapt_summary(&mut entry.summary, icons_dir);
    }
    for entry in &mut res.items {
        adapt_summary(&mut entry.summary, icons_dir);
    }
}

pub fn adapt_recently_viewed(items: &mut [RecentlyViewedApp], icons_dir: &Path) {
    for item in items {
        adapt_summary(&mut item.summary, icons_dir);
    }
}

pub fn adapt_update_item(item: &mut UpdateItem, icons_dir: &Path) {
    adapt_opt_icon(&mut item.icon, icons_dir);
}

pub fn adapt_update_items(items: &mut [UpdateItem], icons_dir: &Path) {
    for item in items {
        adapt_update_item(item, icons_dir);
    }
}

pub fn confirmed_icon_to_string(icon: ConfirmedIcon, icons_dir: &Path) -> Option<String> {
    match icon {
        ConfirmedIcon::LocalPath(p) => path_to_data_uri_in_dir(&p, icons_dir),
        ConfirmedIcon::RemoteUrl(url) => Some(url),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D',
        b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE,
    ];

    #[test]
    fn adapt_icon_str_encodes_inside_icons_dir_and_rejects_outside_paths() {
        let base = std::env::temp_dir().join(format!(
            "yezi-icon-codec-test-{}",
            std::process::id()
        ));
        let icons_dir = base.join("icons");
        let outside_dir = base.join("outside");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&icons_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let inside_file = icons_dir.join("ok.png");
        let outside_file = outside_dir.join("secret.png");
        std::fs::write(&inside_file, MINIMAL_PNG).unwrap();
        std::fs::write(&outside_file, MINIMAL_PNG).unwrap();

        let mut inside_str = inside_file.to_string_lossy().into_owned();
        adapt_icon_str(&mut inside_str, &icons_dir);
        assert!(inside_str.starts_with("data:image/png;base64,"));

        let orig_outside = outside_file.to_string_lossy().into_owned();
        let mut outside_str = orig_outside.clone();
        adapt_icon_str(&mut outside_str, &icons_dir);
        assert_eq!(outside_str, orig_outside);

        let _ = std::fs::remove_dir_all(&base);
    }
}
