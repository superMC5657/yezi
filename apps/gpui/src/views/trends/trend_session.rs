//! 趋势榜会话状态：榜单 SWR 缓存、`board_gen` 竞态防线、批次目录对齐与未收录仓库异步充实。

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use yezi_core::db::UI_PREF_TRENDS_OPTS;
use yezi_core::models::{repo_card_is_fresh, AppSummary, HydratedRepoCard};
use yezi_core::services::{TrendEnrichRequest, TrendEnrichedCard};
use yezi_core::trends::models::{
    TrendBoardId, TrendBoardResponse, TrendBoardStatus, TrendErrorKind, TrendRepoItem,
};

use crate::stores::platform_filter::{match_platform_set_with_loading, PlatformCounts, PlatformId};
use crate::stores::repo_enrich_cache::RepoEnrichCache;
#[cfg(test)]
use crate::stores::selectors::row_alias_keys;

/// 异步充实每次最多送检的未收录仓库上限（对齐 `TrendsView` 40 条批量限制）。
pub const MAX_ENRICH_REPOS: usize = 40;

/// 全部 6 个趋势榜 ID 的固定展示顺序。
pub const ALL_TREND_BOARDS: &[TrendBoardId] = &[
    TrendBoardId::Daily,
    TrendBoardId::Weekly,
    TrendBoardId::Monthly,
    TrendBoardId::New,
    TrendBoardId::Rising,
    TrendBoardId::Healthy,
];

/// 将 Core `ui_prefs_key` 常量重导出，供视图保存 `ui.trends.opts` 时引用。
pub const TRENDS_PREFS_KEY: &str = UI_PREF_TRENDS_OPTS;

/// 规范化仓库 ID 为去空白小写键。
pub fn normalize_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}
/// 持久化到 `ui.trends.opts` 的筛选首选项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrendOpts {
    pub board: TrendBoardId,
}

impl Default for TrendOpts {
    fn default() -> Self {
        Self {
            board: TrendBoardId::Weekly,
        }
    }
}

impl TrendOpts {
    /// 生成 SWR L1 缓存键。
    pub fn cache_key(&self) -> String {
        self.board.as_str().to_owned()
    }
}

/// 从 `ui.trends.opts` JSON 文本容错恢复 [`TrendOpts`]。
pub fn parse_trend_opts(raw: Option<&str>) -> TrendOpts {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return TrendOpts::default();
    };
    serde_json::from_str::<TrendOpts>(text).unwrap_or_default()
}

/// 序列化 [`TrendOpts`] 为持久化 JSON。
pub fn serialize_trend_opts(opts: &TrendOpts) -> Option<String> {
    serde_json::to_string(opts).ok()
}

const BOARD_CACHE_CAPACITY: usize = 200;

#[derive(Debug)]
struct CachedTrendBoard {
    response: TrendBoardResponse,
    received_at: Instant,
}

#[derive(Debug, Default)]
struct TrendBoardCache {
    entries: HashMap<String, CachedTrendBoard>,
    oldest_first: VecDeque<String>,
}

fn board_ttl(key: &str) -> Duration {
    Duration::from_secs(match key.split('|').next() {
        Some("daily") => 60 * 60,
        Some("weekly" | "monthly" | "new") => 12 * 60 * 60,
        _ => 5 * 60,
    })
}

impl TrendBoardCache {
    fn expire(&mut self, now: Instant) {
        self.entries.retain(|key, entry| {
            now.checked_duration_since(entry.received_at)
                .is_some_and(|age| age < board_ttl(key))
        });
        self.oldest_first
            .retain(|key| self.entries.contains_key(key));
    }

    fn touch(&mut self, key: &str) {
        self.oldest_first.retain(|k| k != key);
        self.oldest_first.push_back(key.to_owned());
    }

    fn read(&mut self, key: &str, now: Instant) -> Option<&TrendBoardResponse> {
        self.expire(now);
        if self.entries.contains_key(key) {
            self.touch(key);
        }
        self.entries.get(key).map(|entry| &entry.response)
    }

    fn write(&mut self, key: &str, response: TrendBoardResponse, now: Instant) {
        // A stale fallback can be rendered, but is not a newly fetched snapshot.
        if response.stale || response.status == TrendBoardStatus::Error {
            return;
        }
        self.expire(now);
        self.entries.insert(
            key.to_owned(),
            CachedTrendBoard {
                response,
                received_at: now,
            },
        );
        self.touch(key);
        while self.entries.len() > BOARD_CACHE_CAPACITY {
            let Some(oldest) = self.oldest_first.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }
}

/// 单条展示用的趋势行：保留原始榜单名次与 `stars_gained`，按优先级关联目录或充实摘要。
#[derive(Debug, Clone)]
pub struct DisplayTrendItem {
    /// 榜单原始名次（1-based，筛选平台后仍保持上榜名次）。
    pub rank: usize,
    pub item: TrendRepoItem,
    pub lower_id: String,
    /// 命中的目录 / 本地已收录完整摘要。
    pub catalog_app: Option<AppSummary>,
    /// 未入目录但经 `RepoEnrichCache` / `get_repo_cards_batch` / `enrich_trend_repos` 充实的摘要。
    pub enriched_app: Option<AppSummary>,
    /// 尚在等待异步充实（用于驱动骨架屏与平台待定态）。
    pub enrichment_loading: bool,
}

impl DisplayTrendItem {
    /// 用于展示、安装、跳转详情的最佳可用摘要（目录匹配 > 充实结果）。
    pub fn best_summary(&self) -> Option<&AppSummary> {
        self.catalog_app.as_ref().or(self.enriched_app.as_ref())
    }
}

/// 趋势会话核心状态机（不依赖 GPUI Context，便于单元测试 `board_gen` 竞态丢弃与匹配逻辑）。
#[derive(Debug, Default)]
pub struct TrendSessionState {
    pub opts: TrendOpts,
    /// 单调代际计数：切榜 / 手动刷新 / 离页或账号切换时递增，丢弃所有过期响应。
    pub board_gen: u64,
    pub loading: bool,
    pub refreshing: bool,
    pub enriching: bool,
    pub error_kind: Option<TrendErrorKind>,
    pub stale: bool,
    pub repos: Vec<TrendRepoItem>,
    l1_boards: TrendBoardCache,
    /// 本机已充实条目（L1 `RepoEnrichCache` + L2 `get_repo_cards_batch` + 在线 `enrich_trend_repos`）。
    pub enriched_by_id: HashMap<String, AppSummary>,
    /// 本轮平台懒回填落定后的追踪标志。
    pub confirmed_other_ids: HashSet<String>,
}

impl TrendSessionState {
    /// 开始新一轮榜单请求：递增 `board_gen`，命中 L1 时立即展示陈旧快照实现 SWR，无缓存时显示骨架。
    pub fn begin_fetch(&mut self, force_refresh: bool) -> (u64, String) {
        self.board_gen = self.board_gen.saturating_add(1);
        let key = self.opts.cache_key();
        self.error_kind = None;
        self.enriching = false;
        if force_refresh {
            self.refreshing = !self.repos.is_empty();
            self.loading = self.repos.is_empty();
        } else if let Some(cached) = self.l1_boards.read(&key, Instant::now()) {
            self.repos = cached.repos.clone();
            self.stale = cached.stale;
            self.error_kind = cached.error_kind;
            self.loading = false;
            self.refreshing = true;
        } else {
            self.repos.clear();
            self.stale = false;
            self.loading = true;
            self.refreshing = false;
        }
        (self.board_gen, key)
    }

    /// 落定榜单响应；若 `gen != self.board_gen` 立即丢弃并返回 `false`。
    pub fn apply_board_response(
        &mut self,
        gen: u64,
        key: &str,
        response: TrendBoardResponse,
    ) -> bool {
        if gen != self.board_gen {
            return false;
        }
        self.loading = false;
        self.refreshing = false;
        self.stale = response.stale;
        match response.status {
            TrendBoardStatus::Error => {
                self.error_kind = Some(response.error_kind.unwrap_or(TrendErrorKind::Unavailable));
                if !response.repos.is_empty() {
                    self.repos = response.repos.clone();
                }
            }
            TrendBoardStatus::Empty => {
                self.error_kind = None;
                self.repos.clear();
            }
            TrendBoardStatus::Ok => {
                self.error_kind = None;
                self.repos = response.repos.clone();
            }
        }
        self.l1_boards.write(key, response, Instant::now());
        true
    }

    /// 落定榜单异步失败（IPC / runtime 异常）；若 `gen != self.board_gen` 则丢弃。
    pub fn apply_board_error(&mut self, gen: u64, kind: TrendErrorKind) -> bool {
        if gen != self.board_gen {
            return false;
        }
        self.loading = false;
        self.refreshing = false;
        self.error_kind = Some(kind);
        true
    }

    /// 从共享 [`RepoEnrichCache`] 预填充当前榜单已有的充实摘要，返回待送去 L2 `get_repo_cards_batch` 的 id 列表。
    #[cfg(test)]
    pub fn collect_uncached_ids(
        &mut self,
        cache: &RepoEnrichCache,
        matching_base: &[AppSummary],
        now_ms: u64,
    ) -> Vec<String> {
        self.collect_uncached_indexed(
            cache,
            |key| match_catalog_app(key, matching_base).is_some(),
            now_ms,
        )
    }

    pub fn collect_uncached_indexed(
        &mut self,
        cache: &RepoEnrichCache,
        has_catalog: impl Fn(&str) -> bool,
        now_ms: u64,
    ) -> Vec<String> {
        let mut need_batch = Vec::new();
        let mut seen = HashSet::new();
        for item in &self.repos {
            let lower = normalize_id(&item.id);
            if !seen.insert(lower.clone()) || has_catalog(&lower) {
                continue;
            }
            if let Some(summary) = cache.fresh_card(&lower, now_ms) {
                self.enriched_by_id.insert(lower.clone(), summary.clone());
                if cache.confirmed_other_fresh(&lower, now_ms) {
                    self.confirmed_other_ids.insert(lower);
                }
            } else {
                need_batch.push(item.id.clone());
            }
        }
        need_batch
    }

    /// L2 过期卡和详情回退仍可直展，但只有新鲜卡按原始时间进入 L1。
    /// 私有标记独立于新鲜度，后续在线充实同一个键也要随登出清理。
    pub fn apply_hydrated_cards(
        &mut self,
        gen: u64,
        cards: impl IntoIterator<Item = HydratedRepoCard>,
        cache: &mut RepoEnrichCache,
        now_ms: u64,
    ) -> Vec<String> {
        let mut confirmed = Vec::new();
        if gen != self.board_gen {
            return confirmed;
        }
        for card in cards {
            let lower = normalize_id(&card.summary.core.id);
            if card.is_private {
                cache.record_private_repos(std::slice::from_ref(&lower));
            }
            // 等待 L2 时其他视图可能已写入了新鲜卡。
            if let Some(current) = cache.fresh_card(&lower, now_ms) {
                self.enriched_by_id.insert(lower, current.clone());
                continue;
            }
            if repo_card_is_fresh(card.updated_at, (now_ms / 1000) as i64) {
                cache.put_card(
                    &lower,
                    card.summary.clone(),
                    card.updated_at as u64 * 1000,
                    card.is_private,
                );
            }
            // 平台确认独立于元数据的新鲜度，与 Tauri 的确认池口径一致。
            if card.confirmed_other && card.summary.core.platforms.is_empty() {
                cache.mark_confirmed_other(&lower, now_ms);
                self.confirmed_other_ids.insert(lower.clone());
                confirmed.push(lower.clone());
            }
            self.enriched_by_id.insert(lower, card.summary);
        }
        confirmed
    }

    /// 在线充实接口仅返回成功项的摘要，缺席项继续展示已有快照。
    pub fn apply_online_summaries(
        &mut self,
        gen: u64,
        summaries: impl IntoIterator<Item = TrendEnrichedCard>,
        cache: &mut RepoEnrichCache,
        now_ms: u64,
    ) {
        if gen != self.board_gen {
            return;
        }
        for TrendEnrichedCard {
            summary: app,
            updated_at,
            confirmed_other,
            assets_incomplete,
        } in summaries
        {
            let lower = normalize_id(&app.core.id);
            if repo_card_is_fresh(updated_at, (now_ms / 1000) as i64) {
                if confirmed_other && app.core.platforms.is_empty() {
                    self.confirmed_other_ids.insert(lower.clone());
                }
                cache.put_card(&lower, app.clone(), updated_at as u64 * 1000, false);
            }
            if assets_incomplete || !app.core.platforms.is_empty() {
                self.confirmed_other_ids.remove(&lower);
            }
            self.enriched_by_id.insert(lower, app);
        }
    }

    /// 构造未按平台筛选的完整展示列表（1-based 榜单名次）。
    #[cfg(test)]
    pub fn build_display_items(&self, matching_base: &[AppSummary]) -> Vec<DisplayTrendItem> {
        self.build_display_indexed(|key| match_catalog_app(key, matching_base))
    }

    pub fn build_display_indexed<'a>(
        &self,
        lookup: impl Fn(&str) -> Option<&'a AppSummary>,
    ) -> Vec<DisplayTrendItem> {
        self.repos
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let lower_id = normalize_id(&item.id);
                let catalog_app = lookup(&lower_id).cloned();
                let enriched_app = if catalog_app.is_none() {
                    self.enriched_by_id.get(&lower_id).cloned()
                } else {
                    None
                };
                let enrichment_loading =
                    catalog_app.is_none() && enriched_app.is_none() && self.enriching;
                DisplayTrendItem {
                    rank: idx + 1,
                    item: item.clone(),
                    lower_id,
                    catalog_app,
                    enriched_app,
                    enrichment_loading,
                }
            })
            .collect()
    }

    /// 展示副本不代表新鲜，按 L1 的实际时间判定是否需要充实。
    #[cfg(test)]
    pub fn build_enrich_requests(
        &self,
        cache: &RepoEnrichCache,
        matching_base: &[AppSummary],
        now_ms: u64,
    ) -> Vec<TrendEnrichRequest> {
        self.build_enrich_indexed(
            cache,
            |key| match_catalog_app(key, matching_base).is_some(),
            now_ms,
            false,
        )
    }

    pub fn build_enrich_indexed(
        &self,
        cache: &RepoEnrichCache,
        has_catalog: impl Fn(&str) -> bool,
        now_ms: u64,
        force_refresh: bool,
    ) -> Vec<TrendEnrichRequest> {
        let mut seen = HashSet::new();
        self.repos
            .iter()
            .filter(|item| {
                let key = normalize_id(&item.id);
                !has_catalog(&key)
                    && seen.insert(key)
                    && !cache.is_private_repo(&item.id)
                    && (force_refresh || cache.fresh_card(&item.id, now_ms).is_none())
            })
            .take(MAX_ENRICH_REPOS)
            .map(|item| TrendEnrichRequest {
                owner: item.owner.clone(),
                repo: item.repo.clone(),
            })
            .collect()
    }
}

/// 按小写 id 与别名键从全量目录 + 本地收录集合匹配应用。
#[cfg(test)]
pub fn match_catalog_app<'a>(
    repo_id: &str,
    matching_base: &'a [AppSummary],
) -> Option<&'a AppSummary> {
    let key = normalize_id(repo_id);
    if key.is_empty() {
        return None;
    }
    matching_base.iter().find(|app| {
        if normalize_id(&app.core.id) == key {
            return true;
        }
        row_alias_keys(
            &app.core.id,
            Some(&app.core.owner),
            Some(&app.core.repo),
            app.core.forge.as_deref(),
        )
        .into_iter()
        .any(|alias| alias == key)
    })
}

pub fn trend_row_visible(
    summary: Option<&AppSummary>,
    is_loading: bool,
    selected_platforms: &BTreeSet<PlatformId>,
    resolved_other_ids: &HashSet<String>,
) -> bool {
    !selected_platforms.is_empty()
        && match summary {
            Some(app) => match_platform_set_with_loading(
                Some(&app.core.id),
                &app.core.platforms,
                selected_platforms,
                resolved_other_ids,
            ),
            None => is_loading || selected_platforms.contains(&PlatformId::Other),
        }
}

/// 按全局平台选择过滤展示列表，同时计算未过滤集合的各平台数量分布供侧栏展示。
pub fn partition_trend_display(
    display_items: Vec<DisplayTrendItem>,
    selected_platforms: &BTreeSet<PlatformId>,
    resolved_other_ids: &HashSet<String>,
) -> (Vec<DisplayTrendItem>, PlatformCounts) {
    let counts = crate::stores::selectors::count_platform_rows(
        display_items
            .iter()
            .filter_map(|row| row.best_summary())
            .map(|row| (row.core.id.as_str(), row.core.platforms.as_slice())),
        resolved_other_ids,
    );

    if selected_platforms.is_empty() {
        return (Vec::new(), counts);
    }

    let filtered = display_items
        .into_iter()
        .filter(|row| {
            trend_row_visible(
                row.best_summary(),
                row.enrichment_loading,
                selected_platforms,
                resolved_other_ids,
            )
        })
        .collect();

    (filtered, counts)
}

/// 将核心错误文本归类到 [`TrendErrorKind`]。
pub fn classify_trend_error(err: &str) -> TrendErrorKind {
    let lower = err.to_ascii_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") {
        TrendErrorKind::Timeout
    } else if lower.contains("429") || lower.contains("rate limit") || lower.contains("rate_limit")
    {
        TrendErrorKind::RateLimited
    } else if lower.contains("network") || lower.contains("connect") || lower.contains("dns") {
        TrendErrorKind::Network
    } else {
        TrendErrorKind::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_repo(id: &str, stars: u64, stars_gained: Option<u64>) -> TrendRepoItem {
        let mut parts = id.split('/');
        TrendRepoItem {
            id: id.to_string(),
            name: id.split('/').nth(1).unwrap_or(id).to_string(),
            owner: parts.next().unwrap_or("owner").to_string(),
            repo: parts.next().unwrap_or("repo").to_string(),
            stars,
            stars_gained,
            forks: Some(12),
            description: Some("sample trend repo".to_string()),
            url: Some(format!("https://github.com/{id}")),
        }
    }

    #[test]
    fn new_board_stale_refresh_displays_rows_without_extending_cache_age() {
        let mut session = TrendSessionState::default();
        session.opts.board = TrendBoardId::New;
        let (gen, key) = session.begin_fetch(false);
        let repos = vec![sample_repo("acme/tool", 42, None)];
        assert!(session.apply_board_response(
            gen,
            &key,
            TrendBoardResponse::ok(repos.clone(), false)
        ));
        let original = session.l1_boards.entries[&key].received_at;
        let (gen, key) = session.begin_fetch(true);
        assert!(session.apply_board_response(
            gen,
            &key,
            TrendBoardResponse::ok(repos.clone(), true)
        ));
        assert!(session.stale);
        assert_eq!(session.repos, repos);
        assert!(session
            .l1_boards
            .read(&key, original + board_ttl(&key))
            .is_none());
    }

    #[test]
    fn trend_session_hydration_displays_stale_without_renewing_source_age() {
        use crate::views::trends::trend_card::bare_trend_to_summary;

        let now = 1_700_000_000_i64;
        let now_ms = now as u64 * 1000;
        let mut cache = RepoEnrichCache::default();
        let mut session = TrendSessionState::default();
        let (gen, key) = session.begin_fetch(false);
        let ids = ["acme/atlas", "acme/beacon", "acme/comet"];
        session.apply_board_response(
            gen,
            &key,
            TrendBoardResponse {
                repos: ids.iter().map(|id| sample_repo(id, 1, None)).collect(),
                status: TrendBoardStatus::Ok,
                error_kind: None,
                stale: false,
            },
        );
        assert_eq!(session.collect_uncached_ids(&cache, &[], now_ms), ids);
        let cards: Vec<_> = session
            .build_display_items(&[])
            .iter()
            .zip([now - 43_199, now - 43_200, 0])
            .map(|(row, updated_at)| HydratedRepoCard {
                summary: bare_trend_to_summary(row),
                confirmed_other: false,
                is_private: false,
                updated_at,
            })
            .collect();
        session.enriching = true;
        session.apply_hydrated_cards(gen, cards.clone(), &mut cache, now_ms);
        assert!(session
            .build_display_items(&[])
            .iter()
            .all(|row| row.best_summary().is_some() && !row.enrichment_loading));
        let missing = |s: &TrendSessionState, c: &RepoEnrichCache, ms| {
            s.build_enrich_requests(c, &[], ms)
                .into_iter()
                .map(|r| r.repo)
                .collect::<Vec<_>>()
        };
        assert_eq!(missing(&session, &cache, now_ms + 999), ["beacon", "comet"]);
        assert_eq!(
            missing(&session, &cache, now_ms + 1000),
            ["atlas", "beacon", "comet"]
        );
        assert_eq!(cache.card_count(), 1);

        session.apply_online_summaries(
            gen,
            [TrendEnrichedCard {
                assets_incomplete: false,
                confirmed_other: false,
                summary: cards[2].summary.clone(),
                updated_at: 0,
            }],
            &mut cache,
            now_ms,
        );
        assert!(session.enriched_by_id.contains_key("acme/comet"));
        assert!(cache.peek_card("acme/comet").is_none());
        assert_eq!(missing(&session, &cache, now_ms), ["beacon", "comet"]);

        let (forced, _) = session.begin_fetch(true);
        session.apply_online_summaries(
            gen,
            [TrendEnrichedCard {
                assets_incomplete: false,
                confirmed_other: false,
                summary: cards[1].summary.clone(),
                updated_at: now,
            }],
            &mut cache,
            now_ms,
        );
        assert_eq!(missing(&session, &cache, now_ms), ["beacon", "comet"]);
        session.apply_online_summaries(
            forced,
            cards.into_iter().skip(1).map(|c| TrendEnrichedCard {
                assets_incomplete: false,
                confirmed_other: c.summary.core.repo == "beacon",
                summary: c.summary,
                updated_at: now,
            }),
            &mut cache,
            now_ms,
        );
        assert!(session.collect_uncached_ids(&cache, &[], now_ms).is_empty());
        assert!(session.confirmed_other_ids.contains("acme/beacon"));
        assert!(!session.confirmed_other_ids.contains("acme/comet"));
        let forced = session.build_enrich_indexed(&cache, |id| id == "acme/atlas", now_ms, true);
        assert_eq!(
            forced.iter().map(|r| r.repo.as_str()).collect::<Vec<_>>(),
            ["beacon", "comet"]
        );
        assert!(missing(&session, &cache, now_ms).is_empty());
        assert!(cache.clear_private_repos().is_empty());
    }

    #[test]
    fn trend_session_discards_stale_board_gen_responses() {
        let mut session = TrendSessionState::default();
        let (gen1, key1) = session.begin_fetch(false);
        session.opts.board = TrendBoardId::Monthly;
        let (gen2, key2) = session.begin_fetch(false);
        assert!(gen2 > gen1);

        let stale_resp = TrendBoardResponse {
            repos: vec![sample_repo("old/repo", 100, Some(10))],
            status: TrendBoardStatus::Ok,
            error_kind: None,
            stale: false,
        };
        assert!(!session.apply_board_response(gen1, &key1, stale_resp));
        assert!(session.repos.is_empty());

        let fresh_resp = TrendBoardResponse {
            repos: vec![sample_repo("new/repo", 500, Some(50))],
            status: TrendBoardStatus::Ok,
            error_kind: None,
            stale: true,
        };
        assert!(session.apply_board_response(gen2, &key2, fresh_resp));
        assert_eq!(session.repos.len(), 1);
        assert_eq!(session.repos[0].id, "new/repo");
        assert!(session.stale);
    }

    #[test]
    fn trend_opts_roundtrips_and_handles_corrupt_json() {
        let opts = TrendOpts {
            board: TrendBoardId::Healthy,
        };
        let legacy = r#"{"board":"healthy","language":"rust","category":"dev-tools"}"#;
        assert_eq!(parse_trend_opts(Some(legacy)), opts);
        let encoded = serialize_trend_opts(&opts).expect("serialize opts");
        assert_eq!(encoded, r#"{"board":"healthy"}"#);
        assert_eq!(parse_trend_opts(Some(&encoded)), opts);
        assert_eq!(parse_trend_opts(Some("{invalid")), TrendOpts::default());
        assert_eq!(parse_trend_opts(None), TrendOpts::default());
    }

    #[test]
    fn trend_session_preserves_none_stars_gained_without_zero_fill() {
        let mut session = TrendSessionState::default();
        let (gen, key) = session.begin_fetch(false);
        session.apply_board_response(
            gen,
            &key,
            TrendBoardResponse {
                repos: vec![sample_repo("a/b", 42, None)],
                status: TrendBoardStatus::Ok,
                error_kind: None,
                stale: false,
            },
        );
        let items = session.build_display_items(&[]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].item.stars_gained, None);
    }
}

#[cfg(test)]
mod issue24_cache_tests {
    use super::*;

    #[test]
    fn issue24_board_cache_enforces_ttl_lru_and_ignores_stale_renewal() {
        let base = Instant::now();
        for (key, ttl) in [
            ("daily", 3600),
            ("weekly", 43200),
            ("monthly", 43200),
            ("new", 43200),
            ("healthy", 300),
        ] {
            let mut cache = TrendBoardCache::default();
            cache.write(key, TrendBoardResponse::empty(), base);
            let just_before = base + Duration::from_secs(ttl - 1);
            assert!(cache.read(key, just_before).is_some());
            cache.write(key, TrendBoardResponse::ok(Vec::new(), true), just_before);
            assert!(cache.read(key, base + Duration::from_secs(ttl)).is_none());
            assert!(cache.entries.is_empty());
        }

        let mut cache = TrendBoardCache::default();
        for i in 0..BOARD_CACHE_CAPACITY {
            cache.write(&format!("daily|{i}"), TrendBoardResponse::empty(), base);
        }
        assert!(cache.read("daily|0", base).is_some());
        cache.write("daily|last", TrendBoardResponse::empty(), base);
        assert_eq!(cache.entries.len(), BOARD_CACHE_CAPACITY);
        assert!(cache.read("daily|1", base).is_none());
        assert!(cache.read("daily|0", base).is_some());
    }
}
