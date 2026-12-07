//! 目录状态域：严格隔离 `full_catalog_apps` 与 `search_local_apps`，管理本地库合并、最近浏览掩码与未收录补充池。

use crate::stores::selectors::{
    build_catalog_id_set, custom_entry_to_summary, is_local_library_status, restamp_local_marks,
    select_merged_catalog_apps,
};
use std::collections::HashMap;
use yezi_core::db::CustomAppEntry;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;
use yezi_core::services::RecentlyViewedApp;

/// 最近浏览前端清空遮罩（存储于 `ui_prefs` 的 `ui.recent.views_mask` 键，保留后端 `view_history` 供画像使用）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentViewsMask {
    pub cleared_at_sec: i64,
    pub reopened_at_ms: HashMap<String, i64>,
}

impl RecentViewsMask {
    pub fn from_json(raw: Option<&str>) -> Self {
        let Some(src) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Self::default();
        };
        parse_recent_mask_json(src).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        let entries: Vec<String> = self
            .reopened_at_ms
            .iter()
            .map(|(k, v)| format!("\"{}\":{}", escape_json_str(k), v))
            .collect();
        format!(
            "{{\"clearedAtSec\":{},\"reopenedAt\":{{{}}}}}",
            self.cleared_at_sec,
            entries.join(",")
        )
    }

    pub fn mark_cleared(&mut self, items: &[RecentlyViewedApp], now_sec: i64) {
        let max_viewed = items
            .iter()
            .map(|item| item.viewed_at)
            .filter(|&v| v > 0)
            .max()
            .unwrap_or(0);
        self.cleared_at_sec = now_sec.max(max_viewed).max(1);
        self.reopened_at_ms.clear();
    }

    pub fn unmask_app(&mut self, app_id: &str, now_ms: i64) -> bool {
        if self.cleared_at_sec <= 0 {
            return false;
        }
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return false;
        }
        self.reopened_at_ms.insert(key, now_ms);
        true
    }

    pub fn filter_items(&self, items: Vec<RecentlyViewedApp>) -> Vec<RecentlyViewedApp> {
        if self.cleared_at_sec <= 0 {
            return items;
        }
        let mut kept: Vec<(usize, i64, RecentlyViewedApp)> = Vec::new();
        let mut has_reopened = false;
        for (idx, item) in items.into_iter().enumerate() {
            let key = canonical_lookup_id(&item.summary.core.id);
            let reopened_ms = self.reopened_at_ms.get(&key).copied();
            let viewed_ms = item.viewed_at.saturating_mul(1000);
            let after_clear = item.viewed_at > self.cleared_at_sec;
            if let Some(reopened) = reopened_ms {
                has_reopened = true;
                kept.push((idx, viewed_ms.max(reopened), item));
            } else if after_clear {
                kept.push((idx, viewed_ms, item));
            }
        }
        if has_reopened && kept.len() > 1 {
            kept.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        kept.into_iter().map(|(_, _, item)| item).collect()
    }
}

fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn parse_recent_mask_json(src: &str) -> Option<RecentViewsMask> {
    let bytes = src.as_bytes();
    let mut pos = 0usize;
    let skip_ws = |p: &mut usize| {
        while let Some(&b) = bytes.get(*p) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                *p += 1;
            } else {
                break;
            }
        }
    };
    let parse_str = |p: &mut usize| -> Option<String> {
        skip_ws(p);
        if bytes.get(*p) != Some(&b'"') {
            return None;
        }
        *p += 1;
        let mut out = String::new();
        while *p < bytes.len() {
            let b = bytes[*p];
            if b == b'"' {
                *p += 1;
                return Some(out);
            }
            if b == b'\\' {
                *p += 1;
                let esc = *bytes.get(*p)?;
                *p += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    _ => out.push(esc as char),
                }
            } else {
                let ch = src[*p..].chars().next()?;
                out.push(ch);
                *p += ch.len_utf8();
            }
        }
        None
    };
    let parse_i64 = |p: &mut usize| -> Option<i64> {
        skip_ws(p);
        let start = *p;
        if bytes.get(*p) == Some(&b'-') {
            *p += 1;
        }
        while let Some(&b) = bytes.get(*p) {
            if b.is_ascii_digit() {
                *p += 1;
            } else {
                break;
            }
        }
        if *p == start {
            return None;
        }
        src[start..*p].parse::<i64>().ok()
    };

    skip_ws(&mut pos);
    if bytes.get(pos) != Some(&b'{') {
        return None;
    }
    pos += 1;
    let mut mask = RecentViewsMask::default();
    skip_ws(&mut pos);
    if bytes.get(pos) == Some(&b'}') {
        return Some(mask);
    }

    loop {
        let key = parse_str(&mut pos)?;
        skip_ws(&mut pos);
        if bytes.get(pos) != Some(&b':') {
            return None;
        }
        pos += 1;
        skip_ws(&mut pos);

        match key.as_str() {
            "clearedAtSec" => {
                mask.cleared_at_sec = parse_i64(&mut pos)?.max(0);
            }
            "reopenedAt" => {
                if bytes.get(pos) != Some(&b'{') {
                    return None;
                }
                pos += 1;
                skip_ws(&mut pos);
                if bytes.get(pos) != Some(&b'}') {
                    loop {
                        let app_key = canonical_lookup_id(&parse_str(&mut pos)?);
                        skip_ws(&mut pos);
                        if bytes.get(pos) != Some(&b':') {
                            return None;
                        }
                        pos += 1;
                        let ts = parse_i64(&mut pos)?;
                        if !app_key.is_empty() && ts > 0 {
                            mask.reopened_at_ms.insert(app_key, ts);
                        }
                        skip_ws(&mut pos);
                        match bytes.get(pos) {
                            Some(&b',') => pos += 1,
                            Some(&b'}') => {
                                pos += 1;
                                break;
                            }
                            _ => return None,
                        }
                    }
                } else {
                    pos += 1;
                }
            }
            _ => return None,
        }

        skip_ws(&mut pos);
        match bytes.get(pos) {
            Some(&b',') => pos += 1,
            Some(&b'}') => break,
            _ => return None,
        }
    }
    Some(mask)
}

/// 全局目录与搜索隔离容器。
#[derive(Debug, Clone)]
pub struct CatalogStore {
    /// 权威全量远端目录（来自 `search_apps("")`，绝不受顶栏搜索词裁剪）。
    pub full_catalog_apps: Vec<AppSummary>,
    /// 顶栏搜索命中的本地段（仅顶栏搜索非空时更新，仅 `SearchResultsView` 消费）。
    pub search_local_apps: Vec<AppSummary>,
    /// 顶栏在线搜索命中段（仅 `SearchResultsView` 消费）。
    pub online_apps: Vec<AppSummary>,
    /// 顶栏搜索词。
    pub search_query: String,
    /// 当前活跃的在线搜索会话 ID（用于回声窗门控）。
    pub current_search_id: String,
    /// 未归档且属于本地库（`collected`/`local_collected`/`submitted`）的自维护摘要行。
    pub local_library_summaries: Vec<AppSummary>,
    /// 自维护草稿表是否已完成首读（`false` 时 `restamp` 原样透传已有本地标注）。
    pub local_library_loaded: bool,
    /// `show_custom` 开关（默认 `true`）。
    pub show_custom: bool,
    /// 合并远端全量与本地库的权威派生切片。
    pub full_merged_catalog_apps: Vec<AppSummary>,
    /// 最近浏览展示条目（经 `RecentViewsMask` 过滤并叠加本地收录标记）。
    pub recently_viewed: Vec<RecentlyViewedApp>,
    /// 最近浏览清空掩码。
    pub recent_views_mask: RecentViewsMask,
    /// 收藏/关注未收录占位补充池。
    pub uncataloged_extra_apps: Vec<AppSummary>,
}

impl Default for CatalogStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CatalogStore {
    pub fn new() -> Self {
        Self {
            full_catalog_apps: Vec::new(),
            search_local_apps: Vec::new(),
            online_apps: Vec::new(),
            search_query: String::new(),
            current_search_id: String::new(),
            local_library_summaries: Vec::new(),
            local_library_loaded: false,
            show_custom: true,
            full_merged_catalog_apps: Vec::new(),
            recently_viewed: Vec::new(),
            recent_views_mask: RecentViewsMask::default(),
            uncataloged_extra_apps: Vec::new(),
        }
    }

    pub fn recompute_merged(&mut self) {
        self.full_merged_catalog_apps = select_merged_catalog_apps(
            &self.full_catalog_apps,
            &self.local_library_summaries,
            self.show_custom,
            None,
        );
    }

    /// 刷新权威全量远端目录（不会触碰 `search_local_apps`），并重标最近浏览行。
    pub fn set_full_catalog_apps(&mut self, apps: Vec<AppSummary>) {
        self.full_catalog_apps = apps;
        self.recompute_merged();
        self.restamp_recent_views();
    }

    /// 更新顶栏搜索本地结果（不会触碰 `full_catalog_apps`）。
    pub fn set_search_local_apps(&mut self, apps: Vec<AppSummary>) {
        self.search_local_apps = apps;
    }

    /// 更新在线搜索结果（不会触碰 `full_catalog_apps`）。
    pub fn set_online_apps(&mut self, apps: Vec<AppSummary>) {
        self.online_apps = apps;
    }

    /// 设置顶栏搜索词；若搜索词清空则清空搜索结果段，绝不影响 `full_catalog_apps`。
    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search_query = query.into();
        if self.search_query.trim().is_empty() {
            self.search_local_apps.clear();
            self.online_apps.clear();
            self.current_search_id.clear();
        }
    }

    /// 从后端 `custom_apps` 全量条目刷新本地库摘要并重标最近浏览行。
    pub fn sync_local_library_from_entries(&mut self, entries: &[CustomAppEntry]) {
        self.local_library_loaded = true;
        self.local_library_summaries = entries
            .iter()
            .filter(|e| !e.archived && is_local_library_status(Some(e.status.as_str())))
            .map(custom_entry_to_summary)
            .collect();
        self.recompute_merged();
        self.restamp_recent_views();
    }

    pub fn set_show_custom(&mut self, show: bool) {
        if self.show_custom != show {
            self.show_custom = show;
            self.recompute_merged();
        }
    }

    /// 按当前权威目录与本地库重标最近浏览行的 `is_cataloged` / `source` / `status`。
    pub fn restamp_recent_views(&mut self) {
        if self.recently_viewed.is_empty() {
            return;
        }
        let catalog_ids = build_catalog_id_set(&self.full_catalog_apps);
        let local_opt = self
            .local_library_loaded
            .then_some(self.local_library_summaries.as_slice());
        let raw_summaries: Vec<AppSummary> = self
            .recently_viewed
            .iter()
            .map(|r| r.summary.clone())
            .collect();
        let restamped = restamp_local_marks(&raw_summaries, &catalog_ids, local_opt);
        for (entry, updated) in self.recently_viewed.iter_mut().zip(restamped) {
            entry.summary = updated;
        }
    }

    pub fn set_recently_viewed(&mut self, items: Vec<RecentlyViewedApp>) {
        let filtered = self.recent_views_mask.filter_items(items);
        self.recently_viewed = filtered;
        self.restamp_recent_views();
    }

    pub fn recently_viewed_summaries(&self) -> Vec<AppSummary> {
        self.recently_viewed
            .iter()
            .map(|r| r.summary.clone())
            .collect()
    }

    /// 返回合并本地库并按 `search_query` 过滤后的搜索本地段（仅 `SearchResultsView` 消费）。
    pub fn search_merged_apps(&self) -> Vec<AppSummary> {
        let q = self.search_query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        select_merged_catalog_apps(
            &self.search_local_apps,
            &self.local_library_summaries,
            self.show_custom,
            Some(q),
        )
    }

    /// 跨列表同步写入已落盘图标本地路径。
    pub fn patch_icons(&mut self, target_id: &str, icon_path: &str) {
        let key = canonical_lookup_id(target_id);
        if key.is_empty() || icon_path.trim().is_empty() {
            return;
        }
        let patch_slice = |items: &mut [AppSummary]| {
            for item in items {
                if canonical_lookup_id(&item.core.id) == key {
                    item.core.icon = icon_path.to_string();
                }
            }
        };
        patch_slice(&mut self.full_catalog_apps);
        patch_slice(&mut self.full_merged_catalog_apps);
        patch_slice(&mut self.search_local_apps);
        patch_slice(&mut self.online_apps);
        patch_slice(&mut self.uncataloged_extra_apps);
        for rec in &mut self.recently_viewed {
            if canonical_lookup_id(&rec.summary.core.id) == key {
                rec.summary.core.icon = icon_path.to_string();
            }
        }
    }

    /// 回写轻量探测得到的平台列表至各非权威列表缓存。
    pub fn patch_platforms(&mut self, patched: &HashMap<String, Vec<String>>) {
        if patched.is_empty() {
            return;
        }
        let apply = |items: &mut [AppSummary]| {
            for item in items {
                let key = canonical_lookup_id(&item.core.id);
                if let Some(platforms) = patched.get(&key) {
                    if !platforms.is_empty() {
                        item.core.platforms = platforms.clone();
                    }
                }
            }
        };
        apply(&mut self.search_local_apps);
        apply(&mut self.online_apps);
        apply(&mut self.uncataloged_extra_apps);
        for rec in &mut self.recently_viewed {
            let key = canonical_lookup_id(&rec.summary.core.id);
            if let Some(platforms) = patched.get(&key) {
                if !platforms.is_empty() {
                    rec.summary.core.platforms = platforms.clone();
                }
            }
        }
    }

    /// 详情拉取落定后写透各列表缓存中的公共元数据（保留本地收录标记与已确认的高优先级图标）。
    pub fn patch_detail_summary(&mut self, detail: &yezi_core::models::AppDetail) {
        let key = canonical_lookup_id(&detail.core.id);
        if key.is_empty() {
            return;
        }
        let apply_one = |core: &mut yezi_core::models::AppCore| {
            core.stars = detail.core.stars;
            core.forks = detail.core.forks;
            if !detail.core.license.trim().is_empty() {
                core.license = detail.core.license.clone();
            }
            if !detail.core.latest_version.trim().is_empty() {
                core.latest_version = detail.core.latest_version.clone();
            }
            if !detail.core.platforms.is_empty() {
                core.platforms = detail.core.platforms.clone();
            }
            if !detail.core.description.trim().is_empty() {
                core.description = detail.core.description.clone();
            }
            if detail.core.description_en.is_some() {
                core.description_en = detail.core.description_en.clone();
            }
            if detail.core.homepage.is_some() {
                core.homepage = detail.core.homepage.clone();
            }
            if detail.core.is_verified {
                core.is_verified = true;
            }
            if !detail.core.icon.trim().is_empty() && core.icon.trim().is_empty() {
                core.icon = detail.core.icon.clone();
            }
        };
        let patch_slice = |items: &mut [AppSummary]| {
            for item in items {
                if canonical_lookup_id(&item.core.id) == key {
                    apply_one(&mut item.core);
                }
            }
        };
        patch_slice(&mut self.full_catalog_apps);
        patch_slice(&mut self.full_merged_catalog_apps);
        patch_slice(&mut self.search_local_apps);
        patch_slice(&mut self.online_apps);
        patch_slice(&mut self.uncataloged_extra_apps);
        for rec in &mut self.recently_viewed {
            if canonical_lookup_id(&rec.summary.core.id) == key {
                apply_one(&mut rec.summary.core);
            }
        }
    }

    pub fn find_by_id(&self, id: &str) -> Option<&AppSummary> {
        let key = canonical_lookup_id(id);
        if key.is_empty() {
            return None;
        }
        self.full_merged_catalog_apps
            .iter()
            .find(|a| canonical_lookup_id(&a.core.id) == key)
            .or_else(|| {
                self.search_local_apps
                    .iter()
                    .find(|a| canonical_lookup_id(&a.core.id) == key)
            })
            .or_else(|| {
                self.online_apps
                    .iter()
                    .find(|a| canonical_lookup_id(&a.core.id) == key)
            })
            .or_else(|| {
                self.recently_viewed
                    .iter()
                    .find(|r| canonical_lookup_id(&r.summary.core.id) == key)
                    .map(|r| &r.summary)
            })
            .or_else(|| {
                self.uncataloged_extra_apps
                    .iter()
                    .find(|a| canonical_lookup_id(&a.core.id) == key)
            })
    }
}
