//! 搜索结果会话与双层列表缓存（`SearchListCache` + 世代防竞态门控 + 私有仓登出清理）。

use crate::stores::repo_enrich_cache::RepoEnrichCache;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

/// L1 新鲜窗口：5 分钟内命中可零网络直出。
pub const SEARCH_LIST_FRESH_MS: u64 = 5 * 60 * 1000;
/// L1/L2 列表缓存总生存期：30 分钟。
pub const SEARCH_LIST_TTL_MS: u64 = 30 * 60 * 1000;
/// 每个命名空间至多保留 50 条分页列表索引。
pub const SEARCH_LIST_MAX_ENTRIES: usize = 50;
/// L2 快照前端写入上限（32 KiB）。
pub const SEARCH_LIST_DB_MAX_BYTES: usize = 32 * 1024;
/// 在线搜索默认每页条数。
pub const DEFAULT_ONLINE_PER_PAGE: u32 = 20;

/// 归一化搜索词：去首尾空白、小写、连续空白压为单个空格。
pub fn normalize_search_query(query: &str) -> String {
    query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// 构造 L2 SQLite 缓存键 `"{norm}|{page}|{per_page}"` 与归一化查询词。
pub fn build_search_list_db_key(query: &str, page: u32, per_page: u32) -> (String, String) {
    let norm = normalize_search_query(query);
    let p = page.max(1);
    let pp = per_page.max(1);
    (format!("{norm}|{p}|{pp}"), norm)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchListIndexEnvelope {
    pub v: u8,
    pub ids: Vec<String>,
    pub has_more: bool,
}

impl SearchListIndexEnvelope {
    pub fn parse(json: &str) -> Option<Self> {
        let parsed: Self = serde_json::from_str(json).ok()?;
        if parsed.v != 2 || parsed.ids.is_empty() {
            return None;
        }
        let mut clean = Vec::with_capacity(parsed.ids.len());
        let mut seen = HashSet::new();
        for raw in parsed.ids {
            let id = canonical_lookup_id(&raw);
            if !id.is_empty() && seen.insert(id.clone()) {
                clean.push(id);
            }
        }
        if clean.is_empty() {
            return None;
        }
        Some(Self {
            v: 2,
            ids: clean,
            has_more: parsed.has_more,
        })
    }

    pub fn to_json(&self) -> Option<String> {
        let json = serde_json::to_string(self).ok()?;
        (json.len() <= SEARCH_LIST_DB_MAX_BYTES).then_some(json)
    }
}

#[derive(Debug, Clone)]
struct SearchListEntry {
    at_ms: u64,
    ids: Vec<String>,
    has_more: bool,
    has_private: bool,
}

#[derive(Debug, Clone)]
pub struct SearchListHit {
    pub rows: Vec<AppSummary>,
    pub has_more: bool,
    pub has_private: bool,
    pub is_fresh: bool,
}

/// 写入一页在线搜索结果所需的参数（`SearchListCache::write` 与持久化共用）。
#[derive(Debug, Clone, Copy)]
pub struct SearchPageWrite<'a> {
    pub query: &'a str,
    pub page: u32,
    pub per_page: u32,
    pub rows: &'a [AppSummary],
    pub has_more: bool,
    pub has_private: bool,
    pub now_ms: u64,
}

/// 内存态搜索分页缓存（按 `"{norm}|{page}|{per_page}"` 索引有序 ID 列表并共享卡片表）。
#[derive(Debug, Clone, Default)]
pub struct SearchListCache {
    entries: HashMap<String, SearchListEntry>,
    order: VecDeque<String>,
    cards: HashMap<String, AppSummary>,
}

impl SearchListCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn gc_cards(&mut self) {
        self.order.retain(|key| self.entries.contains_key(key));
        let referenced: HashSet<&str> = self
            .entries
            .values()
            .flat_map(|e| e.ids.iter().map(String::as_str))
            .collect();
        self.cards.retain(|k, _| referenced.contains(k.as_str()));
    }

    pub fn sweep_expired(&mut self, now_ms: u64) {
        let before = self.entries.len();
        self.entries.retain(|_, entry| {
            now_ms
                .checked_sub(entry.at_ms)
                .is_some_and(|elapsed| elapsed < SEARCH_LIST_TTL_MS)
        });
        if self.entries.len() != before {
            self.gc_cards();
        }
    }

    pub fn read(
        &mut self,
        query: &str,
        page: u32,
        per_page: u32,
        now_ms: u64,
    ) -> Option<SearchListHit> {
        let (key, norm) = build_search_list_db_key(query, page, per_page);
        if norm.is_empty() {
            return None;
        }
        let entry = self.entries.get(&key)?;
        let Some(elapsed) = now_ms
            .checked_sub(entry.at_ms)
            .filter(|&age| age < SEARCH_LIST_TTL_MS)
        else {
            self.entries.remove(&key);
            self.gc_cards();
            return None;
        };
        let rows: Vec<AppSummary> = entry
            .ids
            .iter()
            .filter_map(|id| self.cards.get(id).cloned())
            .collect();
        if rows.is_empty() {
            return None;
        }
        Some(SearchListHit {
            rows,
            has_more: entry.has_more,
            has_private: entry.has_private,
            is_fresh: elapsed < SEARCH_LIST_FRESH_MS,
        })
    }

    pub fn write(&mut self, entry: &SearchPageWrite<'_>, enrich_cache: &mut RepoEnrichCache) {
        self.index_page(entry, |id, row| {
            // 单仓标记由搜索响应或磁盘卡片提供，整页标记只控制登出清理。
            if row.core.is_cataloged != Some(true) {
                enrich_cache.put_card(id, row.clone(), entry.now_ms);
            }
        });
    }

    /// 搜索与 Star 分别持有一份索引，复用分页去重、容量、生命周期和卡片回收。
    pub(crate) fn index_page(
        &mut self,
        entry: &SearchPageWrite<'_>,
        mut on_card: impl FnMut(&str, &AppSummary),
    ) {
        let SearchPageWrite {
            query,
            page,
            per_page,
            rows,
            has_more,
            has_private,
            now_ms,
        } = *entry;
        let (key, norm) = build_search_list_db_key(query, page, per_page);
        if norm.is_empty() || rows.is_empty() {
            return;
        }
        let mut ids = Vec::with_capacity(rows.len());
        let mut seen = HashSet::new();
        for row in rows {
            let id = canonical_lookup_id(&row.core.id);
            if id.is_empty() || !seen.insert(id.clone()) {
                continue;
            }
            self.cards.insert(id.clone(), row.clone());
            on_card(&id, row);
            ids.push(id);
        }
        if ids.is_empty() {
            return;
        }
        self.order.retain(|k| k != &key);
        self.order.push_back(key.clone());
        let replaced = self.entries.insert(
            key.clone(),
            SearchListEntry {
                at_ms: now_ms,
                ids,
                has_more,
                has_private,
            },
        );
        let mut evicted = replaced.is_some_and(|old| old.ids.iter().any(|id| !seen.contains(id)));
        while self.entries.len() > SEARCH_LIST_MAX_ENTRIES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if oldest != key {
                self.entries.remove(&oldest);
                evicted = true;
            }
        }
        if evicted {
            self.gc_cards();
        }
    }

    /// 旧页可能引用后来转为私有的卡片，退出时也要一起丢弃。
    pub(super) fn clear_private_entries(&mut self, private_ids: &HashSet<String>) -> usize {
        let before = self.entries.len();
        self.entries.retain(|_, entry| {
            !entry.has_private && !entry.ids.iter().any(|id| private_ids.contains(id))
        });
        let removed = before.saturating_sub(self.entries.len());
        if removed > 0 {
            self.gc_cards();
        }
        removed
    }

    #[cfg(test)]
    pub(super) fn private_page_count(&self) -> usize {
        self.entries
            .values()
            .filter(|page| page.has_private)
            .count()
    }

    pub(super) fn cached_card_mut(&mut self, key: &str) -> Option<&mut AppSummary> {
        self.cards.get_mut(key)
    }

    pub fn patch_icon(&mut self, target_id: &str, icon_path: &str) {
        let norm = canonical_lookup_id(target_id);
        if norm.is_empty() {
            return;
        }
        if let Some(card) = self.cards.get_mut(&norm) {
            card.core.icon = icon_path.to_string();
        }
    }
}

/// 在线搜索异常类型（用于映射 `StatusBanner` 与登录配额引导）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnlineSearchErrorKind {
    RateLimited,
    Network,
    Unavailable,
}

pub fn classify_online_error(err: &str) -> OnlineSearchErrorKind {
    let lower = err.to_ascii_lowercase();
    if lower.contains("403")
        || lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("ratelimit")
        || lower.contains("限流")
    {
        OnlineSearchErrorKind::RateLimited
    } else if lower.contains("timeout")
        || lower.contains("dns")
        || lower.contains("connect")
        || lower.contains("network")
        || lower.contains("网络")
    {
        OnlineSearchErrorKind::Network
    } else {
        OnlineSearchErrorKind::Unavailable
    }
}

/// 搜索结果状态管理：维护查询世代 `search_seq` / `search_id`、分页游标、错误态与 L1 列表缓存。
#[derive(Debug, Clone, Default)]
pub struct SearchStore {
    pub search_seq: u64,
    local_search_seq: u64,
    pub current_search_id: String,
    pub active_query: String,
    pub is_searching_local: bool,
    pub is_searching_online: bool,
    pub online_search_performed: bool,
    pub online_has_more: bool,
    pub is_loading_online_more: bool,
    pub online_page: u32,
    pub online_query: String,
    pub online_error: Option<OnlineSearchErrorKind>,
    /// 续页失败时保留已加载的列表和页码，重试只请求下一页。
    pub online_more_error: Option<OnlineSearchErrorKind>,
    pub list_cache: SearchListCache,
}

impl SearchStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换搜索词或清空搜索：递增 `search_seq`，重置在线搜索态并关闭旧 `search_id` 回声窗。
    pub fn begin_query(&mut self, query: &str) -> u64 {
        self.search_seq = self.search_seq.wrapping_add(1);
        self.local_search_seq = self.local_search_seq.wrapping_add(1);
        let seq = self.search_seq;
        self.active_query = query.trim().to_string();
        self.is_searching_local = !self.active_query.is_empty();
        self.reset_online_state(seq);
        seq
    }

    /// 重查相同关键词时只作废之前的本地请求，保留在线会话。
    pub(super) fn begin_local_search(&mut self) -> u64 {
        self.local_search_seq = self.local_search_seq.wrapping_add(1);
        self.is_searching_local = true;
        self.local_search_seq
    }

    pub(super) fn leave_route(&mut self) {
        self.search_seq = self.search_seq.wrapping_add(1);
        self.local_search_seq = self.local_search_seq.wrapping_add(1);
        self.is_searching_online = false;
        self.is_loading_online_more = false;
        self.current_search_id = format!("local-{}", self.search_seq);
    }

    pub(super) fn is_local_search_current(&self, seq: u64) -> bool {
        self.local_search_seq == seq
    }

    /// 重置在线搜索态并关闭旧回声窗（`local-{seq}`）。
    pub fn reset_online_state(&mut self, seq: u64) {
        self.is_searching_online = false;
        self.online_search_performed = false;
        self.is_loading_online_more = false;
        self.online_has_more = false;
        self.online_page = 1;
        self.online_query.clear();
        self.online_error = None;
        self.online_more_error = None;
        self.current_search_id = format!("local-{seq}");
    }

    /// 发起显式在线搜索：递增 `search_seq` 并签发新 `search_id`。
    pub fn begin_online_search(&mut self, query: &str, now_ms: u64) -> (u64, String) {
        self.search_seq = self.search_seq.wrapping_add(1);
        let seq = self.search_seq;
        let trimmed = query.trim().to_string();
        let sid = format!("search-{seq}-{now_ms}");
        self.active_query = trimmed.clone();
        self.online_query = trimmed;
        self.is_searching_online = true;
        self.is_loading_online_more = false;
        self.online_error = None;
        self.online_more_error = None;
        self.current_search_id = sid.clone();
        (seq, sid)
    }

    /// 世代门控：仅当回包 `seq` 等于当前 `search_seq` 时采纳。
    pub fn is_seq_current(&self, seq: u64) -> bool {
        self.search_seq == seq
    }

    pub fn settle_search_id(&mut self, sid: &str) {
        let trimmed = sid.trim();
        if !trimmed.is_empty() {
            self.current_search_id = trimmed.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::models::AppCore;

    fn make_app(id: &str) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: id.to_string(),
                description_en: None,
                owner: "o".to_string(),
                repo: "r".to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "desc".to_string(),
                stars: 10,
                forks: 1,
                license: "MIT".to_string(),
                latest_version: "1.0.0".to_string(),
                category: "dev".to_string(),
                category_name: "开发工具".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: Some(false),
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[test]
    fn search_generation_rejects_out_of_order_responses() {
        let mut store = SearchStore::new();
        let (seq1, _) = store.begin_online_search("rust", 100);
        let (seq2, _) = store.begin_online_search("gpui", 200);

        assert!(!store.is_seq_current(seq1));
        assert!(store.is_seq_current(seq2));
        store.settle_search_id("server-id");
        assert_eq!(store.current_search_id, "server-id");

        // 查询切换后旧 search_id 被关闭
        let seq3 = store.begin_query("zed");
        assert!(!store.is_seq_current(seq2));
        assert!(store.is_seq_current(seq3));
        assert!(store.current_search_id.starts_with("local-"));
    }

    #[test]
    fn replacing_a_page_drops_only_unreferenced_cards() {
        let mut cache = SearchListCache::new();
        let mut enrich = RepoEnrichCache::new();
        let mut write = |page, rows: &[AppSummary]| {
            cache.write(
                &SearchPageWrite {
                    query: "rust",
                    page,
                    per_page: 2,
                    rows,
                    has_more: false,
                    has_private: false,
                    now_ms: 100,
                },
                &mut enrich,
            );
        };
        write(1, &[make_app("org/shared"), make_app("org/old")]);
        write(2, &[make_app("org/shared")]);
        for i in 0..100 {
            write(1, &[make_app(&format!("org/{i}"))]);
        }
        assert_eq!(cache.cards.len(), 2);
        assert!(cache.cards.contains_key("org/99"));
        assert_eq!(
            cache.read("rust", 2, 2, 101).unwrap().rows[0].core.id,
            "org/shared"
        );
        assert!(cache.read("rust", 2, 2, 99).is_none());
        assert_eq!(cache.cards.len(), 1);
        assert_eq!(cache.order.len(), 1);
    }

    #[test]
    fn logout_clears_private_search_list_cache_and_keeps_public() {
        let mut store = SearchStore::new();
        let mut enrich = RepoEnrichCache::new();
        let now = 1_000_000;

        store.list_cache.write(
            &SearchPageWrite {
                query: "previously public",
                page: 1,
                per_page: 20,
                rows: &[make_app("org/private-repo")],
                has_more: false,
                has_private: false,
                now_ms: now - 1,
            },
            &mut enrich,
        );
        enrich.record_private_repos(&["ORG/private-repo".into()]);
        store.list_cache.write(
            &SearchPageWrite {
                query: "secret",
                page: 1,
                per_page: 20,
                rows: &[make_app("org/private-repo"), make_app("org/visible")],
                has_more: false,
                has_private: true,
                now_ms: now,
            },
            &mut enrich,
        );
        store.list_cache.write(
            &SearchPageWrite {
                query: "public",
                page: 1,
                per_page: 20,
                rows: &[make_app("org/public-repo")],
                has_more: false,
                has_private: false,
                now_ms: now,
            },
            &mut enrich,
        );

        assert!(store.list_cache.read("secret", 1, 20, now + 100).is_some());
        assert!(store.list_cache.read("public", 1, 20, now + 100).is_some());

        assert!(enrich.is_private_repo("org/private-repo"));
        assert!(!enrich.is_private_repo("org/visible"));
        let removed = enrich.clear_private_repos();
        let cleared = store.list_cache.clear_private_entries(&removed);
        assert!(enrich.peek_card("org/visible").is_some());
        assert_eq!(cleared, 2);
        assert!(store
            .list_cache
            .read("previously public", 1, 20, now + 200)
            .is_none());
        assert!(!store.list_cache.cards.contains_key("org/private-repo"));
        assert!(store.list_cache.read("secret", 1, 20, now + 200).is_none());
        assert!(enrich.peek_card("org/private-repo").is_none());
        assert!(store.list_cache.read("public", 1, 20, now + 200).is_some());
        assert!(enrich.peek_card("org/public-repo").is_some());
    }

    #[test]
    fn search_list_envelope_roundtrip_and_query_normalization() {
        let (k1, n1) = build_search_list_db_key("  Rust   Desk ", 1, 20);
        let (k2, n2) = build_search_list_db_key("rust desk", 1, 20);
        assert_eq!(k1, k2);
        assert_eq!(n1, "rust desk");
        assert_eq!(n2, "rust desk");

        let env = SearchListIndexEnvelope {
            v: 2,
            ids: vec!["RustDesk/RustDesk".to_string()],
            has_more: true,
        };
        let json = env.to_json().unwrap();
        let parsed = SearchListIndexEnvelope::parse(&json).unwrap();
        assert_eq!(parsed.ids, vec!["rustdesk/rustdesk".to_string()]);
        assert!(parsed.has_more);
    }
}
