//! Star 同步会话状态域与 L1/L2 索引缓存。
//!
//! - 私有查询键 `@me:<login>` 与普通公开查询隔离；
//! - 登出、401 失效或切换账号时立即清空所有 `@me:` 私有内存缓存及关联卡片；
//! - 列表选项持久化于 SQLite `ui_prefs`（`ui.starred.opts`）。

use crate::stores::search_store::{SEARCH_LIST_FRESH_MS, SEARCH_LIST_TTL_MS};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use yezi_core::db::UI_PREF_STARRED_OPTS;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::AppSummary;

pub const STARRED_PER_PAGE: u32 = 20;
pub const STARRED_OPTS_PREF_KEY: &str = UI_PREF_STARRED_OPTS;
pub const STARRED_L2_TTL_MS: u64 = 12 * 60 * 60 * 1000;
pub const STARRED_L2_MAX_PERSISTED_PAGES: usize = 3;
pub const STARRED_L2_MAX_PERSISTED_ROWS: usize = 60;
pub const STARRED_L2_MAX_BYTES: usize = 32 * 1024;
const MAX_QUERY_MEMORIES: usize = 15;
const PRIVATE_QUERY_PREFIX: &str = "@me:";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum StarredOpts {
    SelfAccount,
    User { username: String },
}

impl StarredOpts {
    pub fn parse_json(raw: Option<&str>) -> Option<Self> {
        let raw = raw?.trim();
        if raw.is_empty() {
            return None;
        }
        #[derive(Deserialize)]
        struct RawOpts {
            mode: Option<String>,
            username: Option<String>,
        }
        let parsed: RawOpts = serde_json::from_str(raw).ok()?;
        match parsed.mode.as_deref() {
            Some("self") | Some("selfaccount") => Some(Self::SelfAccount),
            Some("user") => {
                let u = parsed.username?.trim().to_string();
                (!u.is_empty()).then_some(Self::User { username: u })
            }
            _ => None,
        }
    }

    pub fn to_json(&self) -> String {
        match self {
            Self::SelfAccount => serde_json::json!({ "mode": "self" }).to_string(),
            Self::User { username } => {
                serde_json::json!({ "mode": "user", "username": username }).to_string()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StarredPageIds {
    pub page: u32,
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StarredCacheEnvelope {
    pub v: u8,
    pub pages: Vec<StarredPageIds>,
    pub has_more: bool,
}

impl StarredCacheEnvelope {
    pub fn from_pages(page_ids: &[StarredPageIds], has_more: bool) -> Option<Self> {
        let mut pages = Vec::new();
        let mut remaining = STARRED_L2_MAX_PERSISTED_ROWS;
        for p in page_ids.iter().take(STARRED_L2_MAX_PERSISTED_PAGES) {
            if remaining == 0 {
                break;
            }
            let mut ids = Vec::new();
            for raw in &p.ids {
                if remaining == 0 {
                    break;
                }
                let canon = canonical_lookup_id(raw);
                if !canon.is_empty() && !ids.contains(&canon) {
                    ids.push(canon);
                    remaining -= 1;
                }
            }
            if !ids.is_empty() {
                pages.push(StarredPageIds { page: p.page, ids });
            }
        }
        if pages.is_empty() {
            return None;
        }
        let persisted_all = page_ids.len() <= pages.len()
            && page_ids
                .iter()
                .zip(pages.iter())
                .all(|(a, b)| a.ids.len() <= b.ids.len());
        Some(Self {
            v: 2,
            pages,
            has_more: if persisted_all { has_more } else { true },
        })
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let parsed: Self = serde_json::from_str(raw).ok()?;
        if parsed.v != 2 || parsed.pages.is_empty() {
            return None;
        }
        Some(parsed)
    }

    pub fn to_json(&self) -> Option<String> {
        let json = serde_json::to_string(self).ok()?;
        (json.len() <= STARRED_L2_MAX_BYTES).then_some(json)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarredTarget {
    pub username: Option<String>,
    pub key: String,
    pub input: String,
}

impl StarredTarget {
    pub fn resolve(input: &str, login: Option<&str>) -> Option<Self> {
        let trimmed = input.trim();
        let login_clean = login.map(str::trim).filter(|s| !s.is_empty());
        if trimmed.is_empty() {
            let l = login_clean?;
            return Some(Self {
                username: None,
                key: self_query_key(l),
                input: String::new(),
            });
        }
        if let Some(l) = login_clean {
            if trimmed.eq_ignore_ascii_case(l) {
                return Some(Self {
                    username: None,
                    key: self_query_key(l),
                    input: trimmed.to_string(),
                });
            }
        }
        Some(Self {
            username: Some(trimmed.to_string()),
            key: format!("user:{}", trimmed.to_ascii_lowercase()),
            input: trimmed.to_string(),
        })
    }

    pub fn owner_scope(&self) -> String {
        if self.key.starts_with(PRIVATE_QUERY_PREFIX) {
            self.key.clone()
        } else {
            self.username
                .as_deref()
                .unwrap_or(&self.key)
                .to_ascii_lowercase()
        }
    }
}

pub fn self_query_key(login: &str) -> String {
    format!(
        "{PRIVATE_QUERY_PREFIX}{}",
        login.trim().to_ascii_lowercase()
    )
}

pub fn is_private_starred_key(key: &str) -> bool {
    key.starts_with(PRIVATE_QUERY_PREFIX)
}

#[derive(Debug, Clone)]
pub struct StarredQueryMemory {
    pub target: StarredTarget,
    pub pages: u32,
    pub has_more: bool,
    pub empty_pages: Vec<u32>,
    pub page_ids: Vec<StarredPageIds>,
}

#[derive(Debug, Clone)]
pub struct StarredRestoredQuery {
    pub memory: StarredQueryMemory,
    pub rows: Vec<AppSummary>,
    pub is_fresh: bool,
}

#[derive(Debug, Clone)]
struct StarredPageEntry {
    at_ms: u64,
    ids: Vec<String>,
    has_more: bool,
}

/// Star 同步会话状态与 L1 分页缓存（挂在全局 `AppStore` 上，确保视图未挂载时登出/401 也可即时清私）。
#[derive(Debug, Clone, Default)]
pub struct StarredSessionStore {
    memories: HashMap<String, StarredQueryMemory>,
    memory_order: VecDeque<String>,
    last_query_key: Option<String>,
    network_synced_keys: HashSet<String>,
    last_seen_login: Option<String>,
    page_cache: HashMap<String, StarredPageEntry>,
    cards: HashMap<String, AppSummary>,
}

impl StarredSessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn page_cache_key(query_key: &str, page: u32) -> String {
        format!("{query_key}|{page}|{STARRED_PER_PAGE}")
    }

    pub fn memory_count(&self) -> usize {
        self.memories.len()
    }

    pub fn private_memory_count(&self) -> usize {
        self.memories
            .keys()
            .filter(|k| is_private_starred_key(k))
            .count()
    }

    pub fn private_page_count(&self) -> usize {
        self.page_cache
            .keys()
            .filter(|k| is_private_starred_key(k))
            .count()
    }

    pub fn last_query_memory(&self) -> Option<&StarredQueryMemory> {
        self.last_query_key
            .as_deref()
            .and_then(|k| self.memories.get(k))
    }

    pub fn get_query_memory(&self, key: &str) -> Option<&StarredQueryMemory> {
        self.memories.get(key)
    }

    pub fn remember_query(&mut self, memory: StarredQueryMemory) {
        let key = memory.target.key.clone();
        self.memory_order.retain(|k| k != &key);
        self.memory_order.push_back(key.clone());
        self.memories.insert(key.clone(), memory);
        while self.memories.len() > MAX_QUERY_MEMORIES {
            if let Some(oldest) = self.memory_order.pop_front() {
                if oldest == key {
                    self.memory_order.push_back(oldest);
                    break;
                }
                self.memories.remove(&oldest);
            }
        }
        self.last_query_key = Some(key);
    }

    /// 过期页只用于空屏展示，不能延长 L1 或记录为同步成功。
    pub fn record_network_page(
        &mut self,
        key: &str,
        page: u32,
        result: &yezi_core::models::StarredPageResult,
        now_ms: u64,
    ) {
        if result.is_stale == Some(true) {
            // 任何一页回退都禁止续期整份快照，直到下一轮首页同步。
            self.network_synced_keys.remove(key);
            return;
        }
        if page == 1 {
            self.mark_network_synced(key);
        }
        if !result.rows.is_empty() {
            self.write_page(key, page, &result.rows, result.has_more, now_ms);
        }
    }

    pub fn write_page(
        &mut self,
        query_key: &str,
        page: u32,
        rows: &[AppSummary],
        has_more: bool,
        now_ms: u64,
    ) {
        let mut ids = Vec::with_capacity(rows.len());
        for row in rows {
            let key = canonical_lookup_id(&row.core.id);
            if !key.is_empty() {
                ids.push(key.clone());
                self.cards.insert(key, row.clone());
            }
        }
        let cache_key = Self::page_cache_key(query_key, page);
        self.page_cache.insert(
            cache_key,
            StarredPageEntry {
                at_ms: now_ms,
                ids,
                has_more,
            },
        );
    }

    pub fn read_page(
        &mut self,
        query_key: &str,
        page: u32,
        now_ms: u64,
    ) -> Option<(Vec<AppSummary>, bool, bool)> {
        let cache_key = Self::page_cache_key(query_key, page);
        let entry = self.page_cache.get(&cache_key)?.clone();
        let elapsed = now_ms.checked_sub(entry.at_ms)?;
        if elapsed >= SEARCH_LIST_TTL_MS {
            self.page_cache.remove(&cache_key);
            self.gc_cards();
            return None;
        }
        let rows: Vec<AppSummary> = entry
            .ids
            .iter()
            .filter_map(|id| self.cards.get(id).cloned())
            .collect();
        if rows.len() != entry.ids.len() {
            self.page_cache.remove(&cache_key);
            self.gc_cards();
            return None;
        }
        Some((rows, entry.has_more, elapsed < SEARCH_LIST_FRESH_MS))
    }

    pub fn restore_query(&mut self, query_key: &str, now_ms: u64) -> Option<StarredRestoredQuery> {
        let mem = self.memories.get(query_key)?.clone();
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let mut is_fresh = true;
        for p in 1..=mem.pages {
            if mem.empty_pages.contains(&p) {
                continue;
            }
            let (page_rows, _, page_fresh) = self.read_page(query_key, p, now_ms)?;
            if !page_fresh {
                is_fresh = false;
            }
            for row in page_rows {
                let k = canonical_lookup_id(&row.core.id);
                if !k.is_empty() && seen.insert(k) {
                    rows.push(row);
                }
            }
        }
        Some(StarredRestoredQuery {
            memory: mem,
            rows,
            is_fresh,
        })
    }

    pub fn mark_network_synced(&mut self, key: &str) {
        self.network_synced_keys.insert(key.to_string());
    }

    pub fn is_network_synced(&self, key: &str) -> bool {
        self.network_synced_keys.contains(key)
    }

    pub(super) fn cached_card_mut(&mut self, key: &str) -> Option<&mut AppSummary> {
        self.cards.get_mut(key)
    }

    pub fn patch_icon(&mut self, app_id: &str, path: &str) {
        let key = canonical_lookup_id(app_id);
        if let Some(card) = self.cards.get_mut(&key) {
            card.core.icon = path.to_string();
        }
    }

    fn gc_cards(&mut self) {
        if self.cards.is_empty() {
            return;
        }
        let referenced: HashSet<&str> = self
            .page_cache
            .values()
            .flat_map(|e| e.ids.iter().map(String::as_str))
            .collect();
        self.cards.retain(|k, _| referenced.contains(k.as_str()));
    }

    /// 立即清空所有 `@me:` 私有 Star 查询记忆与缓存页面/卡片。
    pub fn forget_private_queries(&mut self) {
        self.memories.retain(|k, _| !is_private_starred_key(k));
        self.memory_order.retain(|k| !is_private_starred_key(k));
        self.network_synced_keys
            .retain(|k| !is_private_starred_key(k));
        if self
            .last_query_key
            .as_deref()
            .is_some_and(is_private_starred_key)
        {
            self.last_query_key = None;
        }
        self.page_cache.retain(|k, _| !is_private_starred_key(k));
        self.gc_cards();
    }

    /// 记录当前登录用户名；若发生登出或账号切换则立即清除私有 `@me:` 缓存。
    pub fn note_login(&mut self, login: Option<&str>) {
        let normalized = login
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase);
        if let Some(prev) = &self.last_seen_login {
            if normalized.as_ref() != Some(prev) {
                self.forget_private_queries();
            }
        }
        self.last_seen_login = normalized;
    }

    pub fn reset_all(&mut self) {
        self.memories.clear();
        self.memory_order.clear();
        self.last_query_key = None;
        self.network_synced_keys.clear();
        self.last_seen_login = None;
        self.page_cache.clear();
        self.cards.clear();
    }
}
