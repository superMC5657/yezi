//! 单仓富卡共享缓存（`RepoEnrichCache`）：搜索、趋势与详情共用的 L1 内存池（12h TTL / 600 条 FIFO）。
//!
//! - 写入按字段非破坏合并，空平台不覆盖具平台，具平台到达即自动撤销已确认 Other；
//! - 剥离运行时目录标注（`source`/`status`/`is_cataloged`），避免目录状态污染共享池；
//! - 登出或 401 时按记录的私有仓库集合精准清理。

use crate::components::is_placeholder_description;
use crate::stores::icon_store::is_local_image_path;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

/// 富卡池 TTL：12 小时。
pub const REPO_ENRICH_CACHE_TTL_MS: u64 = yezi_core::models::REPO_CARD_FRESH_TTL_SECS as u64 * 1000;
/// 富卡池容量上限：600 条。
pub const REPO_ENRICH_CACHE_MAX_ENTRIES: usize = 600;

fn is_fresh(timestamp_ms: u64, now_ms: u64, ttl_ms: u64) -> bool {
    now_ms
        .checked_sub(timestamp_ms)
        .is_some_and(|elapsed| elapsed < ttl_ms)
}

fn is_placeholder_version(v: &str) -> bool {
    let t = v.trim();
    t.is_empty() || t == "..." || t.eq_ignore_ascii_case("latest")
}

fn is_placeholder_license(v: &str) -> bool {
    let t = v.trim();
    t.is_empty()
        || t == "..."
        || t.eq_ignore_ascii_case("opensource")
        || t.eq_ignore_ascii_case("unknown")
        || t.eq_ignore_ascii_case("noassertion")
}

fn is_placeholder_category(v: &str) -> bool {
    let t = v.trim().to_ascii_lowercase();
    matches!(t.as_str(), "" | "external" | "dev" | "system")
}

/// 剥离运行时目录标注，防止写入共享池后污染其他视图判定。
pub fn strip_catalog_annotations(mut summary: AppSummary) -> AppSummary {
    summary.core.source = None;
    summary.core.status = None;
    summary.core.is_cataloged = None;
    summary
}

/// 非破坏字段合并：优先保留新值中的有效字段，新值为空或占位时沿用旧缓存有效字段。
pub fn fill_missing_from_prev(prev: Option<&AppSummary>, mut incoming: AppSummary) -> AppSummary {
    let Some(prev) = prev else {
        return incoming;
    };
    if !prev.core.platforms.is_empty() && incoming.core.platforms.is_empty() {
        incoming.core.platforms = prev.core.platforms.clone();
    }
    if is_placeholder_description(&incoming.core.description)
        && !is_placeholder_description(&prev.core.description)
    {
        incoming.core.description = prev.core.description.clone();
    }
    if incoming
        .core
        .description_en
        .as_deref()
        .is_none_or(is_placeholder_description)
        && prev
            .core
            .description_en
            .as_deref()
            .is_some_and(|s| !is_placeholder_description(s))
    {
        incoming.core.description_en = prev.core.description_en.clone();
    }
    if is_placeholder_version(&incoming.core.latest_version)
        && !is_placeholder_version(&prev.core.latest_version)
    {
        incoming.core.latest_version = prev.core.latest_version.clone();
    }
    if is_placeholder_license(&incoming.core.license) && !is_placeholder_license(&prev.core.license)
    {
        incoming.core.license = prev.core.license.clone();
    }
    if is_placeholder_category(&incoming.core.category)
        && !is_placeholder_category(&prev.core.category)
    {
        incoming.core.category = prev.core.category.clone();
        incoming.core.category_name = prev.core.category_name.clone();
    }
    if incoming
        .core
        .homepage
        .as_deref()
        .is_none_or(|h| h.trim().is_empty())
        && prev
            .core
            .homepage
            .as_deref()
            .is_some_and(|h| !h.trim().is_empty())
    {
        incoming.core.homepage = prev.core.homepage.clone();
    }
    if (incoming.core.icon.trim().is_empty() && !prev.core.icon.trim().is_empty())
        || (!incoming.core.icon.trim().is_empty()
            && !is_local_image_path(Path::new(&incoming.core.icon))
            && is_local_image_path(Path::new(&prev.core.icon)))
    {
        incoming.core.icon = prev.core.icon.clone();
    }
    if incoming.core.stars == 0 && prev.core.stars > 0 {
        incoming.core.stars = prev.core.stars;
    }
    if incoming.core.forks == 0 && prev.core.forks > 0 {
        incoming.core.forks = prev.core.forks;
    }
    incoming
}

#[derive(Debug, Clone)]
struct CachedRepoCard {
    timestamp_ms: u64,
    summary: AppSummary,
}

/// 跨视图单仓富卡 L1 共享缓存。
#[derive(Debug, Clone, Default)]
pub struct RepoEnrichCache {
    cards: HashMap<String, CachedRepoCard>,
    card_order: VecDeque<String>,
    confirmed_other: HashMap<String, u64>,
    confirmed_order: VecDeque<String>,
    private_keys: HashSet<String>,
}

impl RepoEnrichCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn card_count(&self) -> usize {
        self.cards.len()
    }

    pub fn confirmed_other_count(&self) -> usize {
        self.confirmed_other.len()
    }

    /// 写入或非破坏合并单仓富卡；具平台条目自动撤销已确认 Other 标记。
    pub fn put_card(&mut self, key: &str, incoming: AppSummary, now_ms: u64, is_private: bool) {
        let norm = canonical_lookup_id(key);
        if norm.is_empty() {
            return;
        }
        let clean_incoming = strip_catalog_annotations(incoming);
        let prev = self.cards.get(&norm).map(|c| &c.summary);
        let mut merged = fill_missing_from_prev(prev, clean_incoming);
        if merged
            .core
            .icon
            .trim()
            .to_ascii_lowercase()
            .starts_with("data:")
        {
            merged.core.icon.clear();
        }
        let ts = self
            .cards
            .get(&norm)
            .map(|c| c.timestamp_ms.max(now_ms))
            .unwrap_or(now_ms);
        if !self.cards.contains_key(&norm) {
            self.card_order.push_back(norm.clone());
        }
        if !merged.core.platforms.is_empty() {
            self.confirmed_other.remove(&norm);
        }
        self.cards.insert(
            norm.clone(),
            CachedRepoCard {
                timestamp_ms: ts,
                summary: merged,
            },
        );
        if is_private {
            self.private_keys.insert(norm.clone());
        }
        while self.cards.len() > REPO_ENRICH_CACHE_MAX_ENTRIES {
            let Some(oldest) = self.card_order.pop_front() else {
                break;
            };
            if oldest != norm {
                self.cards.remove(&oldest);
            }
        }
    }

    pub(super) fn cached_card_mut(&mut self, key: &str) -> Option<&mut AppSummary> {
        self.cards.get_mut(key).map(|card| &mut card.summary)
    }

    pub fn peek_card(&self, key: &str) -> Option<&AppSummary> {
        let norm = canonical_lookup_id(key);
        if norm.is_empty() {
            return None;
        }
        self.cards.get(&norm).map(|c| &c.summary)
    }

    pub fn peek_fresh_card(&mut self, key: &str, now_ms: u64) -> Option<AppSummary> {
        let norm = canonical_lookup_id(key);
        if norm.is_empty() {
            return None;
        }
        let entry = self.cards.get(&norm)?;
        if !is_fresh(entry.timestamp_ms, now_ms, REPO_ENRICH_CACHE_TTL_MS) {
            self.cards.remove(&norm);
            return None;
        }
        Some(entry.summary.clone())
    }

    /// 只读版 [`Self::peek_fresh_card`]：过期条目视为缺失但不淘汰。
    pub fn fresh_card(&self, key: &str, now_ms: u64) -> Option<&AppSummary> {
        let norm = canonical_lookup_id(key);
        if norm.is_empty() {
            return None;
        }
        self.cards
            .get(&norm)
            .filter(|entry| is_fresh(entry.timestamp_ms, now_ms, REPO_ENRICH_CACHE_TTL_MS))
            .map(|entry| &entry.summary)
    }

    pub fn mark_confirmed_other(&mut self, key: &str, now_ms: u64) {
        let norm = canonical_lookup_id(key);
        if norm.is_empty() {
            return;
        }
        if self
            .cards
            .get(&norm)
            .is_some_and(|c| !c.summary.core.platforms.is_empty())
        {
            return;
        }
        if !self.confirmed_other.contains_key(&norm) {
            self.confirmed_order.push_back(norm.clone());
        }
        self.confirmed_other.insert(norm.clone(), now_ms);
        while self.confirmed_other.len() > REPO_ENRICH_CACHE_MAX_ENTRIES {
            let Some(oldest) = self.confirmed_order.pop_front() else {
                break;
            };
            if oldest != norm {
                self.confirmed_other.remove(&oldest);
            }
        }
    }

    pub fn unmark_confirmed_other(&mut self, key: &str) {
        let norm = canonical_lookup_id(key);
        if !norm.is_empty() {
            self.confirmed_other.remove(&norm);
        }
    }

    pub fn is_confirmed_other_fresh(&mut self, key: &str, now_ms: u64) -> bool {
        let norm = canonical_lookup_id(key);
        if norm.is_empty() {
            return false;
        }
        if self
            .cards
            .get(&norm)
            .is_some_and(|c| !c.summary.core.platforms.is_empty())
        {
            self.confirmed_other.remove(&norm);
            return false;
        }
        let Some(&ts) = self.confirmed_other.get(&norm) else {
            return false;
        };
        if !is_fresh(ts, now_ms, REPO_ENRICH_CACHE_TTL_MS) {
            self.confirmed_other.remove(&norm);
            return false;
        }
        true
    }

    /// 只读版 [`Self::is_confirmed_other_fresh`]：判定结果一致但不清理失效标记。
    pub fn confirmed_other_fresh(&self, key: &str, now_ms: u64) -> bool {
        let norm = canonical_lookup_id(key);
        if norm.is_empty() {
            return false;
        }
        if self
            .cards
            .get(&norm)
            .is_some_and(|c| !c.summary.core.platforms.is_empty())
        {
            return false;
        }
        self.confirmed_other
            .get(&norm)
            .is_some_and(|&ts| is_fresh(ts, now_ms, REPO_ENRICH_CACHE_TTL_MS))
    }

    pub fn is_private_repo(&self, id: &str) -> bool {
        self.private_keys.contains(&canonical_lookup_id(id))
    }

    pub fn record_private_repos(&mut self, ids: &[String]) {
        for raw in ids {
            let norm = canonical_lookup_id(raw);
            if !norm.is_empty() {
                self.private_keys.insert(norm);
            }
        }
    }

    /// 登出或 401 吊销时清除所有私有仓库缓存条目，返回被清理的规范 ID 集合。
    pub fn clear_private_repos(&mut self) -> Vec<String> {
        let removed: Vec<String> = self.private_keys.drain().collect();
        for key in &removed {
            self.cards.remove(key);
            self.confirmed_other.remove(key);
        }
        if !removed.is_empty() {
            let removed_set: HashSet<&str> = removed.iter().map(String::as_str).collect();
            self.card_order
                .retain(|k| !removed_set.contains(k.as_str()));
            self.confirmed_order
                .retain(|k| !removed_set.contains(k.as_str()));
        }
        removed
    }

    pub fn sweep_expired(&mut self, now_ms: u64) {
        self.cards
            .retain(|_, entry| is_fresh(entry.timestamp_ms, now_ms, REPO_ENRICH_CACHE_TTL_MS));
        self.confirmed_other
            .retain(|_, ts| is_fresh(*ts, now_ms, REPO_ENRICH_CACHE_TTL_MS));
    }

    /// 使用共享池中已有信息补全入参行缺失的平台、描述或图标（保留入参自身的目录标注）。
    pub fn hydrate_row(&self, row: AppSummary) -> AppSummary {
        let key = canonical_lookup_id(&row.core.id);
        let Some(cached) = self.cards.get(&key) else {
            return row;
        };
        let is_cataloged = row.core.is_cataloged;
        let source = row.core.source.clone();
        let status = row.core.status.clone();
        let mut merged = fill_missing_from_prev(Some(&cached.summary), row);
        merged.core.is_cataloged = is_cataloged;
        merged.core.source = source;
        merged.core.status = status;
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::models::AppCore;

    fn sample_repo(id: &str, platforms: Vec<&str>) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: id.split('/').next_back().unwrap_or(id).to_string(),
                description_en: Some("English desc".to_string()),
                owner: "acme".to_string(),
                repo: "demo".to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "中文简介".to_string(),
                stars: 42,
                forks: 3,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: platforms.into_iter().map(str::to_string).collect(),
                is_cataloged: Some(true),
                source: Some("local".to_string()),
                status: Some("collected".to_string()),
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[test]
    fn repo_enrich_cache_merges_non_destructively_and_evicts_private_on_logout() {
        let mut cache = RepoEnrichCache::new();
        let now = 1_000_000;

        cache.put_card(
            "acme/secret",
            sample_repo("acme/secret", vec!["windows"]),
            now,
            true,
        );
        cache.put_card(
            "acme/public",
            sample_repo("acme/public", vec![]),
            now,
            false,
        );
        cache.mark_confirmed_other("acme/public", now);
        assert!(cache.is_confirmed_other_fresh("acme/public", now + 100));

        // 具平台条目写入自动撤销 confirmed_other；同时空平台不覆盖已有平台，catalog 标注被剥离
        let stored_secret = cache.peek_card("acme/secret").unwrap();
        assert_eq!(stored_secret.core.is_cataloged, None);
        assert_eq!(stored_secret.core.source, None);

        cache.put_card(
            "acme/public",
            sample_repo("acme/public", vec!["linux"]),
            now + 200,
            false,
        );
        assert!(!cache.is_confirmed_other_fresh("acme/public", now + 300));
        assert_eq!(
            cache.peek_card("acme/public").unwrap().core.platforms,
            vec!["linux".to_string()]
        );

        let cleared = cache.clear_private_repos();
        assert_eq!(cleared, vec!["acme/secret".to_string()]);
        assert!(cache.peek_card("acme/secret").is_none());
        assert!(cache.peek_card("acme/public").is_some());
    }
}
