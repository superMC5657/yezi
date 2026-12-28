//! 广场 Feed 状态机：按需加载、后台讨论脉冲合并、每条目 `mutation_ver` 防止迟到响应（ADR-0029 绝不写入目录/亲和力）。

use std::collections::{BTreeSet, HashMap, HashSet};

use yezi_core::launchpad::{
    LaunchpadEntry, LaunchpadFeedResponse, LaunchpadFilter, LaunchpadPulseItem,
};
use yezi_core::models::AppSummary;

use crate::stores::platform_filter::{match_platform_set, PlatformCounts, PlatformId};
use crate::stores::selectors::select_platform_counts;

use super::sort::{normalize_id, sort_launchpad_items, LaunchpadSortMode};

/// 广场会话纯状态机（不依赖 GPUI Context，便于验证 ADR-0029、乐观变更防抖与排序稳定性）。
#[derive(Debug, Default)]
pub struct LaunchpadFeedState {
    pub feed: Option<LaunchpadFeedResponse>,
    pub loading: bool,
    pub refreshing: bool,
    pub error: Option<String>,
    pub sort_mode: LaunchpadSortMode,
    /// 页内搜索与分类条件，置顶与新品流共用。
    pub filter: LaunchpadFilter,
    /// 单调代际计数：用于图标加载门禁与废弃过时 Feed 响应。
    pub feed_gen: u64,
    pub content_revision: u64,
    /// 按小写 `summary.core.id` 维护每条目的乐观操作代际，阻止在途脉冲覆盖本地 Star/顶帖结果。
    pub mutation_ver: HashMap<String, u64>,
    /// 独立记录 Star 请求，避免同时顶帖使 Star 失败回滚失效。
    pending_stars: HashMap<String, u64>,
    pending_votes: HashMap<String, u64>,
    loading_versions: HashMap<String, u64>,
}

pub(super) struct CardVote {
    pub repo: String,
    pub number: u64,
    pub node: Option<String>,
    pub upvoted: bool,
    pub version: u64,
}

impl LaunchpadFeedState {
    /// 开始新一轮加载：已有缓存时仅显示 `refreshing`，首次无缓存时显示 `loading`。
    pub fn begin_load(&mut self, force_refresh: bool) -> u64 {
        self.loading_versions = self.capture_mutation_versions();
        self.feed_gen = self.feed_gen.saturating_add(1);
        self.error = None;
        if force_refresh && self.feed.is_some() {
            self.refreshing = true;
            self.loading = false;
        } else if self.feed.is_none() {
            self.loading = true;
            self.refreshing = false;
        } else {
            self.refreshing = true;
        }
        self.feed_gen
    }

    /// 落定主清单响应；若 `gen != self.feed_gen` 则丢弃并返回 `false`。
    pub fn apply_feed_response(&mut self, gen: u64, response: LaunchpadFeedResponse) -> bool {
        if gen != self.feed_gen {
            return false;
        }
        self.loading = false;
        self.refreshing = false;
        self.error = None;
        let mut response = response;
        // 顶帖属于当时的讨论。项目改绑或被移除后，旧请求不再阻塞新帖或接收回执。
        let pending_votes = std::mem::take(&mut self.pending_votes);
        for next in response.spotlight.iter_mut().chain(&mut response.items) {
            let key = normalize_id(&next.summary.core.id);
            let mutated = self.loading_versions.get(&key) != self.mutation_ver.get(&key);
            let vote = pending_votes.get(&key);
            if mutated || vote.is_some() {
                if let Some(old) = self.entry(&key) {
                    if mutated {
                        next.summary.core.stars = old.summary.core.stars;
                        next.viewer_has_starred = old.viewer_has_starred;
                    }
                    if next
                        .discussion_repo
                        .eq_ignore_ascii_case(&old.discussion_repo)
                        && next.discussion_number == old.discussion_number
                    {
                        next.discussion_upvotes = old.discussion_upvotes;
                        next.viewer_has_upvoted = old.viewer_has_upvoted;
                        next.discussion_comments_count = old.discussion_comments_count;
                        if let Some(version) = vote {
                            self.pending_votes.insert(key, *version);
                        }
                    }
                }
            }
        }
        self.feed = Some(response);
        self.invalidate_projection();
        true
    }

    /// 落定加载错误；若 `gen != self.feed_gen` 则丢弃。
    pub fn apply_feed_error(&mut self, gen: u64, err: impl Into<String>) -> bool {
        if gen != self.feed_gen {
            return false;
        }
        self.loading = false;
        self.refreshing = false;
        self.feed = None;
        self.invalidate_projection();
        self.error = Some(err.into());
        true
    }

    /// 记录一次同步基准的 `mutation_ver` 快照，供后台脉冲请求发起前捕获。
    pub fn capture_mutation_versions(&self) -> HashMap<String, u64> {
        self.mutation_ver.clone()
    }

    /// 将后台脉冲讨论/星标增量合并到当前 `feed`，自动跳过期间发生本地乐观变更的条目。
    pub fn apply_pulse_items(
        &mut self,
        gen: u64,
        pulses: &[LaunchpadPulseItem],
        captured_versions: &HashMap<String, u64>,
        mut accept_star: impl FnMut(&LaunchpadPulseItem) -> bool,
    ) -> bool {
        if gen != self.feed_gen {
            return false;
        }
        let Some(feed) = self.feed.as_mut() else {
            return false;
        };
        let by_id: HashMap<String, &LaunchpadPulseItem> =
            pulses.iter().map(|p| (normalize_id(&p.id), p)).collect();
        let mut changed = false;

        for entry in feed.spotlight.iter_mut().chain(feed.items.iter_mut()) {
            let key = normalize_id(&entry.summary.core.id);
            let current_ver = self.mutation_ver.get(&key).copied().unwrap_or(0);
            let before_ver = captured_versions.get(&key).copied().unwrap_or(0);
            if current_ver != before_ver
                || self.pending_stars.contains_key(&key)
                || self.pending_votes.contains_key(&key)
            {
                continue;
            }
            if let Some(pulse) = by_id.get(&key) {
                if entry.discussion_number == pulse.discussion_number
                    && entry
                        .discussion_repo
                        .eq_ignore_ascii_case(&pulse.discussion_repo)
                {
                    if let Some(node_id) = pulse
                        .discussion_node_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        entry.discussion_node_id = Some(node_id.to_string());
                    }
                    if let Some(v) = pulse.discussion_upvotes {
                        entry.discussion_upvotes = v;
                    }
                    if pulse.comments_unavailable || pulse.discussion_comments_count.is_some() {
                        entry.discussion_comments_count = pulse.discussion_comments_count;
                    }
                    if let Some(v) = pulse.viewer_has_upvoted {
                        entry.viewer_has_upvoted = v;
                    }
                }
                if accept_star(pulse) {
                    if let Some(v) = pulse.stars {
                        entry.summary.core.stars = v;
                    }
                    if let Some(v) = pulse.viewer_has_starred {
                        entry.viewer_has_starred = v;
                    }
                }
                if let Some(forks) = pulse.forks {
                    entry.summary.core.forks = forks;
                }
                if let Some(ver) = &pulse.latest_version {
                    entry.summary.core.latest_version = ver.clone();
                }
                changed = true;
            }
        }
        if changed {
            self.invalidate_projection();
        }
        changed
    }

    fn invalidate_projection(&mut self) {
        self.content_revision = self.content_revision.wrapping_add(1);
    }

    fn bump(&mut self, key: &str) -> u64 {
        let version = self.mutation_ver.entry(key.to_owned()).or_default();
        *version = version.saturating_add(1);
        *version
    }

    pub fn begin_star(&mut self, app_id: &str) -> Option<(bool, u64)> {
        let key = normalize_id(app_id);
        if self.star_pending(&key) {
            return None;
        }
        let was = self.entry(&key)?.viewer_has_starred;
        let ver = self.bump(&key);
        self.pending_stars.insert(key, ver);
        Some((was, ver))
    }

    pub fn has_pending_stars(&self) -> bool {
        !self.pending_stars.is_empty()
    }

    pub fn star_pending(&self, app_id: &str) -> bool {
        self.pending_stars.contains_key(&normalize_id(app_id))
    }

    pub fn finish_star(&mut self, app_id: &str, ver: u64) -> bool {
        let key = normalize_id(app_id);
        if self.pending_stars.get(&key) != Some(&ver) {
            return false;
        }
        self.pending_stars.remove(&key);
        true
    }

    pub fn apply_star(&mut self, app_id: &str, starred: bool, stars: Option<u64>) {
        let key = normalize_id(app_id);
        if self.entry(&key).is_none() {
            return;
        }
        self.bump(&key);
        self.invalidate_projection();
        if let Some(feed) = &mut self.feed {
            for e in feed
                .spotlight
                .iter_mut()
                .chain(&mut feed.items)
                .filter(|e| normalize_id(&e.summary.core.id) == key)
            {
                e.viewer_has_starred = starred;
                if let Some(count) = stars {
                    e.summary.core.stars = count;
                }
            }
        }
    }

    pub fn reset_viewer(&mut self) {
        self.invalidate_projection();
        self.pending_stars.clear();
        self.pending_votes.clear();
        self.mutation_ver
            .values_mut()
            .for_each(|v| *v = v.saturating_add(1));
        if let Some(feed) = &mut self.feed {
            for entry in feed.spotlight.iter_mut().chain(&mut feed.items) {
                entry.viewer_has_starred = false;
                entry.viewer_has_upvoted = false;
            }
        }
    }

    pub fn upvote_pending(&self, app_id: &str) -> bool {
        self.pending_votes.contains_key(&normalize_id(app_id))
    }

    /// 同步取得同一绑定的写入目标和本人状态，不能混用旧详情。
    pub(super) fn begin_card_vote(&mut self, app_id: &str) -> Option<CardVote> {
        let entry = self.entry(app_id).filter(|e| e.has_discussion())?;
        let repo = entry.discussion_repo.clone();
        let number = entry.discussion_number;
        let node = entry.discussion_node_id.clone();
        let (upvoted, version) = self.begin_vote(app_id)?;
        Some(CardVote {
            repo,
            number,
            node,
            upvoted,
            version,
        })
    }

    fn begin_vote(&mut self, app_id: &str) -> Option<(bool, u64)> {
        let key = normalize_id(app_id);
        if self.upvote_pending(&key) {
            return None;
        }
        let was = self.entry(&key)?.viewer_has_upvoted;
        let ver = self.bump(&key);
        self.pending_votes.insert(key, ver);
        Some((was, ver))
    }

    pub fn finish_vote(&mut self, app_id: &str, ver: u64) -> bool {
        let key = normalize_id(app_id);
        if self.pending_votes.get(&key) != Some(&ver) {
            return false;
        }
        self.pending_votes.remove(&key);
        true
    }

    /// None leaves comments untouched (vote); Some(None) invalidates an untrusted count.
    pub fn apply_discussion(
        &mut self,
        repo: &str,
        number: u64,
        votes: Option<(bool, u64)>,
        comments: Option<Option<u64>>,
    ) {
        let Some(feed) = self.feed.as_mut() else {
            return;
        };
        for e in feed.spotlight.iter_mut().chain(&mut feed.items) {
            if !e.discussion_repo.eq_ignore_ascii_case(repo) || e.discussion_number != number {
                continue;
            }
            let ver = self
                .mutation_ver
                .entry(normalize_id(&e.summary.core.id))
                .or_default();
            *ver = ver.saturating_add(1);
            if let Some((mine, count)) = votes {
                e.viewer_has_upvoted = mine;
                e.discussion_upvotes = count;
            }
            if let Some(total) = comments {
                e.discussion_comments_count = total;
            }
        }
        self.invalidate_projection();
    }

    /// 页内匹配的作品计入平台分布，设备勾选只影响实际显示的卡片。
    pub fn partitioned_views(
        &self,
        selected_platforms: &BTreeSet<PlatformId>,
        now_ms: f64,
    ) -> (
        Vec<LaunchpadEntry>,
        Vec<LaunchpadEntry>,
        PlatformCounts,
        usize,
    ) {
        crate::frame_trace::count("28.launchpad.partition");
        let Some(feed) = self.feed.as_ref() else {
            return (Vec::new(), Vec::new(), PlatformCounts::default(), 0);
        };
        let total_unfiltered = feed.spotlight.len() + feed.items.len();
        let mut seen = HashSet::new();
        let mut other = HashSet::new();
        let mut summaries: Vec<AppSummary> = Vec::new();
        let mut visible = |entry: &LaunchpadEntry| {
            if !self.filter.matches(entry) {
                return false;
            }
            let key = normalize_id(&entry.summary.core.id);
            if seen.insert(key.clone()) {
                if entry.summary.core.platforms.is_empty() {
                    other.insert(key);
                }
                summaries.push(entry.summary.clone());
            }
            match_platform_set(&entry.summary.core.platforms, selected_platforms)
        };
        let visible_spotlight = feed
            .spotlight
            .iter()
            .filter(|e| visible(e))
            .cloned()
            .collect();
        let visible_items = sort_launchpad_items(&feed.items, self.sort_mode, now_ms)
            .into_iter()
            .filter(visible)
            .collect();
        let counts = select_platform_counts(&summaries, &other);
        (visible_spotlight, visible_items, counts, total_unfiltered)
    }

    /// 判断当前 Feed（`spotlight` 或 `items`）是否包含目标聚焦 ID（不区分大小写）。
    pub fn contains_entry(&self, target_id: &str) -> bool {
        self.entry(target_id).is_some()
    }

    pub fn entry(&self, target_id: &str) -> Option<&LaunchpadEntry> {
        let key = normalize_id(target_id);
        let feed = self.feed.as_ref()?;
        feed.spotlight
            .iter()
            .chain(&feed.items)
            .find(|entry| normalize_id(&entry.summary.core.id) == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::launchpad::LaunchpadMaker;
    use yezi_core::models::AppCore;

    fn sample_feed() -> LaunchpadFeedResponse {
        let s1 = AppSummary {
            core: AppCore {
                id: "maker/app1".to_string(),
                name: "App One".to_string(),
                description_en: None,
                owner: "maker".to_string(),
                repo: "app1".to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: String::new(),
                stars: 10,
                forks: 0,
                license: String::new(),
                latest_version: String::new(),
                category: String::new(),
                category_name: String::new(),
                is_verified: false,
                forge: None,
                forge_host: None,
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        };

        LaunchpadFeedResponse {
            spotlight: vec![],
            items: vec![LaunchpadEntry {
                summary: s1,
                maker_note: "Note".to_string(),
                maker_note_en: None,
                qq_group_url: None,
                discord_invite_url: None,
                maker: LaunchpadMaker {
                    login: "maker".to_string(),
                    name: None,
                    avatar_url: String::new(),
                    html_url: String::new(),
                },
                launched_at: "2026-04-09T00:00:00Z".to_string(),
                latest_release_at: None,
                stars_7d_delta: 3,
                discussion_repo: "yezi/discussions".to_string(),
                discussion_number: 12,
                discussion_node_id: None,
                discussion_url: String::new(),
                discussion_comments_count: Some(1),
                discussion_upvotes: 2,
                is_pinned: false,
                pin_until: None,
                pin_tier: None,
                viewer_has_starred: false,
                viewer_has_upvoted: false,
            }],
            discussions_repo: "yezi/discussions".to_string(),
            submit_issue_url: String::new(),
            submit_web_url: String::new(),
            generated_at: None,
            cached_at: None,
            is_stale: false,
        }
    }

    #[test]
    fn refresh_does_not_overwrite_distinct_star_vote_or_comment_receipts() {
        let mut state = LaunchpadFeedState::default();
        let gen = state.begin_load(false);
        state.apply_feed_response(gen, sample_feed());
        let next = state.begin_load(true);
        let baseline = state.capture_mutation_versions();
        state.apply_star("maker/app1", true, Some(71));
        state.apply_discussion("yezi/discussions", 12, Some((true, 4)), Some(Some(17)));
        state.apply_star("maker/app1", false, None);
        state.apply_feed_response(next, sample_feed());
        let entry = state.entry("maker/app1").unwrap();
        assert_eq!(
            (entry.summary.core.stars, entry.viewer_has_starred),
            (71, false)
        );
        assert_eq!(
            (
                entry.discussion_upvotes,
                entry.viewer_has_upvoted,
                entry.discussion_comments_count
            ),
            (4, true, Some(17))
        );
        assert_ne!(baseline, state.capture_mutation_versions());
        let (_, pending) = state.begin_vote("maker/app1").unwrap();
        assert!(state.upvote_pending("maker/app1"));
        assert!(state.begin_vote("maker/app1").is_none());
        state.reset_viewer();
        assert!(!state.finish_vote("maker/app1", pending));
        let entry = state.entry("maker/app1").unwrap();
        assert_eq!(
            (
                entry.summary.core.stars,
                entry.viewer_has_starred,
                entry.viewer_has_upvoted
            ),
            (71, false, false)
        );
    }

    #[test]
    fn compiled_rebindings_only_submit_the_new_topic() {
        use yezi_core::launchpad::{
            parse_manifest, partition_spotlight_and_recent, sanitize_manifest,
        };
        let manifest = sanitize_manifest(
            parse_manifest(include_str!(
                "../../../../../tests/fixtures/launchpad-projects-feed.json"
            ))
            .unwrap(),
        );
        let (_, items) = partition_spotlight_and_recent(&manifest, 0);
        let mut feed = sample_feed();
        feed.items = items;
        let mut state = LaunchpadFeedState::default();
        let gen = state.begin_load(false);
        state.apply_feed_response(gen, feed);
        for (id, number, node) in [
            ("team/tool", 1, Some("D_old_1")),
            ("gitlab:team/tool", 2, None),
            ("gitlab:team/sub/tool", 3, None),
            ("gitlab:team/sub/group/tool", 11, Some("D_11")),
        ] {
            let target = state.begin_card_vote(id).unwrap();
            assert_eq!(target.repo, "superMC5657/yezi-launchpad");
            assert_eq!(
                (target.number, target.node.as_deref(), target.upvoted),
                (number, node, false)
            );
            state.finish_vote(id, target.version);
        }
    }

    #[test]
    fn rebound_card_does_not_wait_for_an_old_vote_or_accept_its_receipt() {
        let mut state = LaunchpadFeedState::default();
        let gen = state.begin_load(false);
        state.apply_feed_response(gen, sample_feed());
        let (_, old) = state.begin_vote("maker/app1").unwrap();
        let gen = state.begin_load(true);
        let mut rebound = sample_feed();
        rebound.items[0].discussion_repo = "another/forum".into();
        state.apply_feed_response(gen, rebound);
        assert!(!state.upvote_pending("maker/app1"));
        let (_, current) = state.begin_vote("maker/app1").unwrap();
        assert!(!state.finish_vote("maker/app1", old));
        assert!(state.finish_vote("maker/app1", current));
    }

    #[test]
    fn star_completion_and_account_changes_reject_late_results() {
        let mut state = LaunchpadFeedState::default();
        let gen = state.begin_load(false);
        state.apply_feed_response(gen, sample_feed());
        let id = "maker/app1";
        let (_, ver) = state.begin_star(id).unwrap();
        assert!(state.finish_star(id, ver));
        assert!(!state.has_pending_stars());
        state.apply_star(id, true, Some(48));
        assert!(state.entry(id).unwrap().viewer_has_starred);
        let (_, old_ver) = state.begin_star(id).unwrap();
        state.reset_viewer();
        let (_, new_ver) = state.begin_star(id).unwrap();
        assert!(!state.finish_star(id, old_ver));
        assert!(state.finish_star(id, new_ver));
    }

    #[test]
    fn mutation_ver_fence_blocks_stale_pulse_overwrite_and_supports_rollback() {
        let mut state = LaunchpadFeedState::default();
        let gen = state.begin_load(false);
        assert!(state.apply_feed_response(gen, sample_feed()));

        let baseline = state.capture_mutation_versions();
        let (prev_starred, ver) = state.begin_star("maker/app1").expect("entry exists");
        assert!(!prev_starred);
        assert_eq!(state.entry("maker/app1").unwrap().summary.core.stars, 10);

        let stale_pulse = vec![LaunchpadPulseItem {
            id: "maker/app1".to_string(),
            discussion_repo: "yezi/discussions".to_string(),
            discussion_number: 12,
            discussion_node_id: None,
            discussion_upvotes: Some(99),
            discussion_comments_count: Some(5),
            comments_unavailable: false,
            viewer_has_upvoted: Some(false),
            stars: Some(10),
            forks: None,
            latest_version: None,
            viewer_has_starred: Some(false),
        }];
        assert!(
            !state.apply_pulse_items(gen, &stale_pulse, &baseline, |_| panic!(
                "stale pulse reached Star store"
            ))
        );
        let entry = &state.feed.as_ref().unwrap().items[0];
        assert!(!entry.viewer_has_starred);
        assert_eq!(entry.summary.core.stars, 10);

        assert!(state.star_pending("maker/app1"));
        assert!(state.begin_star("maker/app1").is_none());
        let (_, vote_ver) = state.begin_vote("maker/app1").unwrap();
        assert!(state.finish_star("maker/app1", ver));
        assert!(state.finish_vote("maker/app1", vote_ver));
        assert!(!state.star_pending("maker/app1"));
        let entry = &state.feed.as_ref().unwrap().items[0];
        assert!(!entry.viewer_has_starred);
        assert_eq!(entry.summary.core.stars, 10);
    }
}
