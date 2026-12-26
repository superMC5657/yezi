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
use yezi_core::github::models::{
    is_placeholder_card_license, is_placeholder_license, is_placeholder_version,
};
use yezi_core::models::{AppSummary, HydratedRepoCard};

/// 富卡池 TTL：12 小时。
const REPO_ENRICH_CACHE_TTL_MS: u64 = yezi_core::models::REPO_CARD_FRESH_TTL_SECS as u64 * 1000;
/// 富卡池容量上限：600 条。
const REPO_ENRICH_CACHE_MAX_ENTRIES: usize = 600;

fn is_fresh(timestamp_ms: u64, now_ms: u64, ttl_ms: u64) -> bool {
    now_ms
        .checked_sub(timestamp_ms)
        .is_some_and(|elapsed| elapsed < ttl_ms)
}

fn is_placeholder_category(v: &str) -> bool {
    let t = v.trim().to_ascii_lowercase();
    matches!(t.as_str(), "" | "external" | "dev" | "system")
}

/// 剥离运行时目录标注，防止写入共享池后污染其他视图判定。
fn strip_catalog_annotations(mut summary: AppSummary) -> AppSummary {
    summary.core.source = None;
    summary.core.status = None;
    summary.core.is_cataloged = None;
    summary
}

// 写入时保留 GitHub 详情明确返回的 OpenSource，首绘时仍可用已知协议补全裸卡。
fn has_placeholder_card_license(row: &AppSummary) -> bool {
    is_placeholder_card_license(
        &row.core.license,
        row.core.forge.as_deref().unwrap_or_default(),
    )
}

/// 非破坏字段合并：优先保留新值中的有效字段，新值为空或占位时沿用旧缓存有效字段。
fn fill_missing_from_prev(
    prev: Option<&AppSummary>,
    mut incoming: AppSummary,
    placeholder_license: impl Fn(&AppSummary) -> bool,
) -> AppSummary {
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
    if placeholder_license(&incoming) && !placeholder_license(prev) {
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

    /// 写入或非破坏合并单仓富卡；具平台条目自动撤销已确认 Other 标记。
    pub fn put_card(&mut self, key: &str, incoming: AppSummary, now_ms: u64) {
        let norm = canonical_lookup_id(key);
        if norm.is_empty() {
            return;
        }
        let clean_incoming = strip_catalog_annotations(incoming);
        let current = self.cards.get(&norm);
        // 旧页不能刷新已过期的字段。延迟到达的磁盘时间戳也不能让新鲜卡片倒退。
        if current.is_some_and(|c| {
            c.timestamp_ms > now_ms && c.timestamp_ms <= crate::utils::time::now_epoch_ms()
        }) {
            return;
        }
        let prev = current
            .filter(|c| is_fresh(c.timestamp_ms, now_ms, REPO_ENRICH_CACHE_TTL_MS))
            .map(|c| &c.summary);
        let mut merged = fill_missing_from_prev(prev, clean_incoming, has_placeholder_card_license);
        if merged
            .core
            .icon
            .trim()
            .to_ascii_lowercase()
            .starts_with("data:")
        {
            merged.core.icon.clear();
        }
        if current.is_some() {
            self.card_order.retain(|key| key != &norm);
        }
        self.card_order.push_back(norm.clone());
        if !merged.core.platforms.is_empty() {
            self.remove_confirmation(&norm);
        }
        self.cards.insert(
            norm,
            CachedRepoCard {
                timestamp_ms: now_ms,
                summary: merged,
            },
        );
        while self.cards.len() > REPO_ENRICH_CACHE_MAX_ENTRIES {
            let Some(oldest) = self.card_order.pop_front() else {
                break;
            };
            self.cards.remove(&oldest);
        }
    }

    /// 磁盘页的时间只适用于索引。富卡和已确认 Other 各自沿用仓库的更新时间。
    /// 返回供列表展示和分页缓存使用的同一份摘要，避免迟到的磁盘行覆盖更新的发布。
    pub(crate) fn restore_card(
        &mut self,
        card: HydratedRepoCard,
        now_ms: u64,
    ) -> (AppSummary, bool) {
        let id = &card.summary.core.id;
        if card.is_private {
            self.record_private_repos(std::slice::from_ref(id));
        }
        if card.summary.core.is_cataloged == Some(true) {
            return (card.summary, false);
        }
        if yezi_core::models::repo_card_is_fresh(card.updated_at, (now_ms / 1000) as i64) {
            let timestamp = card.updated_at as u64 * 1000;
            if self
                .fresh_timestamp(id, now_ms)
                .is_none_or(|ts| ts <= timestamp)
            {
                // Core 确认的空发布必须先替换旧发布字段，其他元数据仍可补全。
                if card.confirmed_other {
                    if let Some(previous) = self.cached_card_mut(&canonical_lookup_id(id)) {
                        Self::reset_release_fields(previous, &card.summary);
                    }
                }
                self.put_card(id, card.summary.clone(), timestamp);
                if card.confirmed_other {
                    self.mark_confirmed_other(id, timestamp);
                }
            }
        }
        let confirmed = self.confirmed_other_fresh(id, now_ms);
        let summary = self.fresh_card(id, now_ms).cloned().unwrap_or(card.summary);
        (summary, confirmed)
    }

    pub(super) fn reset_release_fields(cached: &mut AppSummary, row: &AppSummary) {
        cached.core.platforms.clear();
        cached
            .core
            .latest_version
            .clone_from(&row.core.latest_version);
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

    pub fn fresh_card(&self, key: &str, now_ms: u64) -> Option<&AppSummary> {
        self.fresh_entry(key, now_ms).map(|entry| &entry.summary)
    }

    pub(crate) fn fresh_timestamp(&self, key: &str, now_ms: u64) -> Option<u64> {
        self.fresh_entry(key, now_ms)
            .map(|entry| entry.timestamp_ms)
    }

    fn fresh_entry(&self, key: &str, now_ms: u64) -> Option<&CachedRepoCard> {
        self.cards
            .get(&canonical_lookup_id(key))
            .filter(|entry| is_fresh(entry.timestamp_ms, now_ms, REPO_ENRICH_CACHE_TTL_MS))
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
        if self.confirmed_other.insert(norm.clone(), now_ms).is_some() {
            self.confirmed_order.retain(|k| k != &norm);
        }
        self.confirmed_order.push_back(norm);
        while self.confirmed_other.len() > REPO_ENRICH_CACHE_MAX_ENTRIES {
            let Some(oldest) = self.confirmed_order.pop_front() else {
                break;
            };
            self.confirmed_other.remove(&oldest);
        }
    }

    fn remove_confirmation(&mut self, key: &str) {
        if self.confirmed_other.remove(key).is_some() {
            self.confirmed_order.retain(|k| k != key);
        }
    }

    pub fn unmark_confirmed_other(&mut self, key: &str) {
        self.remove_confirmation(&canonical_lookup_id(key));
    }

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
    pub fn clear_private_repos(&mut self) -> HashSet<String> {
        let removed = std::mem::take(&mut self.private_keys);
        for key in &removed {
            self.cards.remove(key);
            self.confirmed_other.remove(key);
        }
        if !removed.is_empty() {
            self.card_order.retain(|k| !removed.contains(k));
            self.confirmed_order.retain(|k| !removed.contains(k));
        }
        removed
    }

    /// 使用共享池中已有信息补全入参行缺失的平台、描述或图标（保留入参自身的目录标注）。
    pub fn hydrate_row(&self, row: AppSummary, now_ms: u64) -> AppSummary {
        let cached = self.fresh_card(&row.core.id, now_ms);
        fill_missing_from_prev(cached, row, |r| is_placeholder_license(&r.core.license))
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
    fn repo_card_merge_matches_both_shells() {
        #[derive(serde::Deserialize)]
        struct Case {
            description: String,
            version: String,
            license: String,
            #[serde(rename = "previousLicense")]
            previous_license: Option<String>,
            forge: String,
            expected: [String; 3],
        }
        let cases: Vec<Case> = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/repo-card-merge.json"
        ))
        .unwrap();
        let mut old = sample_repo("org/app", vec![]);
        old.core.description = "已有简介".into();
        old.core.latest_version = "v1".into();
        for case in cases {
            old.core.license = case.previous_license.unwrap_or_else(|| "MIT".into());
            old.core.stars = 12;
            old.core.forks = 3;
            old.core.category = "media".into();
            old.core.category_name = "影音".into();
            let mut next = old.clone();
            next.core.stars = 0;
            next.core.forks = 0;
            next.core.category = "external".into();
            next.core.category_name = "未分类".into();
            next.core.description = case.description;
            next.core.latest_version = case.version;
            next.core.license = case.license;
            next.core.forge = Some(case.forge);
            let row = fill_missing_from_prev(Some(&old), next, has_placeholder_card_license).core;
            assert_eq!((row.stars, row.forks), (12, 3));
            assert_eq!(
                (row.category.as_str(), row.category_name.as_str()),
                ("media", "影音")
            );
            assert_eq!(
                [row.description, row.latest_version, row.license],
                case.expected
            );
        }
    }

    #[test]
    fn hydration_can_fill_github_open_source_from_a_known_license() {
        let mut cache = RepoEnrichCache::new();
        let mut row = sample_repo("org/project", vec![]);
        cache.put_card("org/project", row.clone(), 1);
        row.core.license = "OpenSource".into();
        assert_eq!(cache.hydrate_row(row, 2).core.license, "MIT");
    }

    #[test]
    fn disk_cards_and_confirmations_keep_their_own_expiry() {
        let mut cache = RepoEnrichCache::new();
        let id = "org/disk";
        let mut card = HydratedRepoCard {
            summary: sample_repo(id, vec![]),
            updated_at: 0,
            is_private: true,
            confirmed_other: true,
        };
        card.summary.core.is_cataloged = Some(false);
        let now = REPO_ENRICH_CACHE_TTL_MS + 1000;
        for time in [0, 1, (now / 1000 + 1) as i64] {
            card.updated_at = time;
            assert!(!cache.restore_card(card.clone(), now).1);
            assert!(cache.peek_card(id).is_none());
            assert!(cache.is_private_repo(id));
        }
        card.updated_at = 2;
        assert!(cache.restore_card(card, now).1);
        assert!(cache.fresh_card(id, now).is_some());
        assert!(cache.fresh_card(id, now + 1000).is_none());
        assert!(!cache.confirmed_other_fresh(id, now + 1000));
    }

    #[test]
    fn newer_disk_withdrawal_replaces_the_cached_release() {
        let mut cache = RepoEnrichCache::new();
        let id = "org/withdrawn";
        let mut old = sample_repo(id, vec!["linux"]);
        old.core.is_cataloged = Some(false);
        old.core.latest_version = "v1".into();
        cache.put_card(id, old.clone(), 1000);
        old.core.platforms.clear();
        old.core.latest_version = "latest".into();
        let (row, confirmed) = cache.restore_card(
            HydratedRepoCard {
                summary: old,
                updated_at: 2,
                confirmed_other: true,
                is_private: false,
            },
            3000,
        );
        assert!(confirmed);
        for card in [&row, cache.fresh_card(id, 3000).unwrap()] {
            assert!(card.core.platforms.is_empty());
            assert_eq!(card.core.latest_version, "latest");
        }
    }

    #[test]
    fn late_disk_rows_use_the_new_release_for_display_and_keep_private_flags() {
        let mut cache = RepoEnrichCache::new();
        let id = "org/late";
        let mut latest = sample_repo(id, vec![]);
        latest.core.latest_version = "v2".into();
        cache.put_card(id, latest, 2500);
        cache.mark_confirmed_other(id, 2500);
        for updated_at in [0, 1, 2] {
            let mut old = sample_repo(id, vec!["linux"]);
            old.core.is_cataloged = Some(false);
            let (row, other) = cache.restore_card(
                HydratedRepoCard {
                    summary: old,
                    updated_at,
                    confirmed_other: false,
                    is_private: true,
                },
                3000,
            );
            assert!(other && row.core.platforms.is_empty());
            assert_eq!(row.core.latest_version, "v2");
            assert!(cache.is_private_repo(id));
        }
        let (catalog, other) = cache.restore_card(
            HydratedRepoCard {
                summary: sample_repo(id, vec!["macos"]),
                updated_at: 0,
                confirmed_other: false,
                is_private: false,
            },
            3000,
        );
        assert_eq!(catalog.core.platforms, ["macos"]);
        assert!(!other);
    }

    #[test]
    fn a_future_card_does_not_block_online_writes_after_clock_rollback() {
        let mut cache = RepoEnrichCache::new();
        let id = "org/rollback";
        let now = crate::utils::time::now_epoch_ms();
        cache.put_card(id, sample_repo(id, vec!["linux"]), now + 60_000);
        cache.put_card(id, sample_repo(id, vec![]), now);
        assert!(cache.fresh_card(id, now).unwrap().core.platforms.is_empty());
    }

    #[test]
    fn older_card_cannot_restore_a_withdrawn_release() {
        let mut cache = RepoEnrichCache::new();
        let id = "org/release";
        let mut latest = sample_repo(id, vec![]);
        latest.core.latest_version = "v2".into();
        cache.put_card(id, latest, 200);
        cache.mark_confirmed_other(id, 200);
        cache.put_card(id, sample_repo(id, vec!["linux"]), 100);
        let stored = cache.fresh_card(id, 201).unwrap();
        assert_eq!(stored.core.latest_version, "v2");
        assert!(stored.core.platforms.is_empty());
        assert!(cache.confirmed_other_fresh(id, 201));
    }

    #[test]
    fn expired_fields_cannot_be_hydrated_or_renewed_by_an_empty_row() {
        let mut cache = RepoEnrichCache::new();
        let id = "org/stale";
        cache.put_card(id, sample_repo(id, vec!["linux"]), 500);
        let mut bare = sample_repo(id, vec![]);
        bare.core.latest_version = "latest".into();
        let expires = 500 + REPO_ENRICH_CACHE_TTL_MS;
        assert_eq!(
            cache.hydrate_row(bare.clone(), expires - 1).core.platforms,
            ["linux"]
        );
        assert!(cache
            .hydrate_row(bare.clone(), 499)
            .core
            .platforms
            .is_empty());
        let fresh = cache.hydrate_row(bare, expires);
        assert!(fresh.core.platforms.is_empty());
        cache.put_card(id, fresh, expires);
        let stored = cache.fresh_card(id, expires).unwrap();
        assert!(stored.core.platforms.is_empty());
        assert_eq!(stored.core.latest_version, "latest");
    }

    #[test]
    fn confirmed_queue_drops_revoked_keys_and_evicts_oldest_live_confirmation() {
        let mut cache = RepoEnrichCache::new();
        for i in 0..100 {
            cache.mark_confirmed_other("org/repo", i);
            cache.unmark_confirmed_other("org/repo");
        }
        assert!(cache.confirmed_order.is_empty());
        for i in 0..REPO_ENRICH_CACHE_MAX_ENTRIES {
            cache.mark_confirmed_other(&format!("org/{i}"), 200);
        }
        cache.mark_confirmed_other("org/0", 201);
        cache.mark_confirmed_other("org/new", 202);
        assert!(cache.confirmed_other_fresh("org/0", 203));
        assert!(!cache.confirmed_other_fresh("org/1", 203));
        assert_eq!(cache.confirmed_order.len(), REPO_ENRICH_CACHE_MAX_ENTRIES);
        cache.put_card("org/0", sample_repo("org/0", vec!["linux"]), 204);
        assert!(!cache.confirmed_order.iter().any(|k| k == "org/0"));
    }

    #[test]
    fn repo_enrich_cache_merges_non_destructively_and_evicts_private_on_logout() {
        let mut cache = RepoEnrichCache::new();
        let now = 1_000_000;

        cache.record_private_repos(&["acme/secret".into()]);
        cache.put_card(
            "acme/secret",
            sample_repo("acme/secret", vec!["windows"]),
            now,
        );
        cache.put_card("acme/public", sample_repo("acme/public", vec![]), now);
        cache.mark_confirmed_other("acme/public", now);
        assert!(cache.confirmed_other_fresh("acme/public", now + 100));

        // 具平台条目写入自动撤销 confirmed_other；同时空平台不覆盖已有平台，catalog 标注被剥离
        let stored_secret = cache.peek_card("acme/secret").unwrap();
        assert_eq!(stored_secret.core.is_cataloged, None);
        assert_eq!(stored_secret.core.source, None);

        cache.put_card(
            "acme/public",
            sample_repo("acme/public", vec!["linux"]),
            now + 200,
        );
        assert!(!cache.confirmed_other_fresh("acme/public", now + 300));
        assert_eq!(
            cache.peek_card("acme/public").unwrap().core.platforms,
            vec!["linux".to_string()]
        );

        let cleared = cache.clear_private_repos();
        assert_eq!(cleared, HashSet::from(["acme/secret".to_string()]));
        assert!(cache.peek_card("acme/secret").is_none());
        assert!(cache.peek_card("acme/public").is_some());
    }
}
