//! 广场（Launchpad）远端清单信封与前端出站模型（字段一律 snake_case）。

use crate::models::{AppCore, AppSummary};
use serde::{Deserialize, Serialize};

/// `launchpad.json` 远端信封（`version: 1`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawLaunchpadManifest {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discussions_repo: Option<String>,
    #[serde(default)]
    pub pinned: Vec<RawLaunchpadPin>,
    #[serde(default)]
    pub items: Vec<RawLaunchpadItem>,
}

/// 置顶槽位：`id` 引用 `items` 中的规范标识。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawLaunchpadPin {
    pub id: String,
    pub pin_until: String,
    #[serde(default)]
    pub pin_tier: String,
    #[serde(default)]
    pub pin_order: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadMaker {
    #[serde(default)]
    pub login: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: String,
    #[serde(default)]
    pub html_url: String,
}

// 只接受完整邀请路径；不做 URL 宽松纠错，避免主机混淆、路径归一或重定向参数。
fn invite_url(value: &str, routes: &[(&str, &str)]) -> Option<String> {
    let raw = value.trim_matches(' ');
    if raw.len() > 512 {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let (host, path) = rest.split_once('/')?;
    let &(domain, prefix) = routes
        .iter()
        .find(|(domain, _)| host.eq_ignore_ascii_case(domain))?;
    let token = path.strip_prefix(prefix)?;
    let code = token.strip_suffix('/').unwrap_or(token);
    if code.is_empty()
        || !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    Some(format!("https://{domain}/{prefix}{code}"))
}

pub fn normalize_qq_group_url(value: &str) -> Option<String> {
    invite_url(value, &[("qm.qq.com", "q/")])
}

pub fn normalize_discord_invite_url(value: &str) -> Option<String> {
    invite_url(value, &[("discord.gg", ""), ("discord.com", "invite/")])
}

fn qq_group_url<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    Ok(serde_json::Value::deserialize(de)?
        .as_str()
        .and_then(normalize_qq_group_url))
}

fn discord_invite_url<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    Ok(serde_json::Value::deserialize(de)?
        .as_str()
        .and_then(normalize_discord_invite_url))
}

/// 远端单条新品元数据；缺省字段宽松回落，单条脏数据不拖垮整页。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawLaunchpadItem {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub forge: String,
    #[serde(default)]
    pub forge_host: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub icon_bg: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_en: Option<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub category_name: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub latest_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_release_at: Option<String>,
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default)]
    pub maker_note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker_note_en: Option<String>,
    #[serde(default)]
    pub maker: LaunchpadMaker,
    #[serde(
        default,
        deserialize_with = "qq_group_url",
        skip_serializing_if = "Option::is_none"
    )]
    pub qq_group_url: Option<String>,
    #[serde(
        default,
        deserialize_with = "discord_invite_url",
        skip_serializing_if = "Option::is_none"
    )]
    pub discord_invite_url: Option<String>,
    #[serde(default)]
    pub launched_at: String,
    #[serde(default)]
    pub stars: u64,
    #[serde(default)]
    pub stars_7d_delta: i64,
    #[serde(default)]
    pub forks: u64,
    #[serde(default)]
    pub discussion_repo: String,
    #[serde(default)]
    pub discussion_number: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discussion_node_id: Option<String>,
    #[serde(default)]
    pub discussion_url: String,
    #[serde(default)]
    pub discussion_comments_count: u64,
    #[serde(default)]
    pub discussion_upvotes: u64,
}

/// 前端出站：广场卡片（内嵌全站通用 `AppSummary`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchpadEntry {
    pub summary: AppSummary,
    pub maker_note: String,
    #[serde(default)]
    pub maker_note_en: Option<String>,
    pub maker: LaunchpadMaker,
    #[serde(
        default,
        deserialize_with = "qq_group_url",
        skip_serializing_if = "Option::is_none"
    )]
    pub qq_group_url: Option<String>,
    #[serde(
        default,
        deserialize_with = "discord_invite_url",
        skip_serializing_if = "Option::is_none"
    )]
    pub discord_invite_url: Option<String>,
    pub launched_at: String,
    #[serde(default)]
    pub latest_release_at: Option<String>,
    pub stars_7d_delta: i64,
    pub discussion_repo: String,
    pub discussion_number: u64,
    #[serde(default)]
    pub discussion_node_id: Option<String>,
    pub discussion_url: String,
    pub discussion_comments_count: Option<u64>,
    pub discussion_upvotes: u64,
    pub is_pinned: bool,
    #[serde(default)]
    pub pin_until: Option<String>,
    #[serde(default)]
    pub pin_tier: Option<String>,
    pub viewer_has_starred: bool,
    #[serde(default)]
    pub viewer_has_upvoted: bool,
}

/// `sync_launchpad_discussions` 单条卡片实时脉冲回写载荷。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadPulseItem {
    pub id: String,
    pub discussion_repo: String,
    pub discussion_number: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discussion_node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discussion_upvotes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discussion_comments_count: Option<u64>,
    /// 本轮可见行已推翻旧数；区别于未刷新此字段。
    #[serde(default)]
    pub comments_unavailable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_has_upvoted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stars: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forks: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_has_starred: Option<bool>,
}

/// `get_launchpad_feed` 响应。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchpadFeedResponse {
    pub spotlight: Vec<LaunchpadEntry>,
    pub items: Vec<LaunchpadEntry>,
    pub discussions_repo: String,
    pub submit_issue_url: String,
    pub submit_web_url: String,
    #[serde(default)]
    pub generated_at: Option<String>,
    #[serde(default)]
    pub cached_at: Option<i64>,
    pub is_stale: bool,
}

/// 唯一支持的清单版本。
pub const LAUNCHPAD_MANIFEST_VERSION: u32 = 1;
/// 五端平台枚举（其余值丢弃）。
const KNOWN_PLATFORMS: [&str; 5] = ["windows", "macos", "linux", "android", "ios"];

/// 图标/头像只接受 `https://`（或空串）；`data:` 与其他协议一律剥空。
pub fn sanitize_icon(raw: &str) -> String {
    let t = raw.trim();
    let is_https = t
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
    if is_https && t.len() > 8 {
        t.to_string()
    } else {
        String::new()
    }
}

pub fn normalize_platforms(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in raw {
        let p = p.trim().to_lowercase();
        if KNOWN_PLATFORMS.contains(&p.as_str()) && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// 广场条目规范标识：在 `canonical_app_id` 之上额外拒绝 `.` / `..` 路径段。
pub fn canonical_id(raw: &str) -> Option<String> {
    let id = crate::coord::canonical_app_id(raw)?;
    let coord = id.rsplit(':').next().unwrap_or(&id);
    let ok = coord
        .split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..");
    ok.then_some(id)
}

/// 解析清单文本：版本不符或 JSON 非法返回 `Err`（整页降级），单条脏数据由分流阶段跳过。
pub fn parse_manifest(text: &str) -> Result<RawLaunchpadManifest, String> {
    let manifest: RawLaunchpadManifest =
        serde_json::from_str(text).map_err(|e| format!("解析广场清单 JSON 失败: {}", e))?;
    if manifest.version != LAUNCHPAD_MANIFEST_VERSION {
        return Err(format!("不支持的广场清单版本: {}", manifest.version));
    }
    Ok(manifest)
}

pub fn non_empty(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

impl RawLaunchpadItem {
    /// 旧清单缺少计数或尚未同步时均为 0；只有实时回执可以确认空讨论。
    pub fn snapshot_comments_count(&self) -> Option<u64> {
        (self.discussion_comments_count > 0).then_some(self.discussion_comments_count)
    }

    /// 投影为全站卡片摘要（`canonical_id` 须为已归一的规范标识；图标剥离 `data:`）。
    pub fn to_summary(&self, canonical_id: &str) -> AppSummary {
        let forge = self.forge.trim().to_lowercase();
        let forge = if forge.is_empty() {
            "github".to_string()
        } else {
            forge
        };
        let host = self.forge_host.trim();
        let version = self.latest_version.trim();
        let name = self.name.trim();
        AppSummary {
            core: AppCore {
                id: canonical_id.to_string(),
                name: if name.is_empty() {
                    self.repo.trim().to_string()
                } else {
                    name.to_string()
                },
                description_en: non_empty(&self.description_en),
                owner: self.owner.trim().to_string(),
                repo: self.repo.trim().to_string(),
                icon: sanitize_icon(&self.icon),
                icon_bg: self.icon_bg.trim().to_string(),
                description: self.description.trim().to_string(),
                stars: self.stars,
                forks: self.forks,
                license: self.license.trim().to_string(),
                latest_version: if version.is_empty() {
                    "latest".to_string()
                } else {
                    version.to_string()
                },
                category: self.category.trim().to_string(),
                category_name: self.category_name.trim().to_string(),
                is_verified: false,
                forge: Some(forge),
                forge_host: (!host.is_empty()).then(|| host.to_string()),
                homepage: non_empty(&self.homepage),
                platforms: normalize_platforms(&self.platforms),
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
            },
        }
    }
}

/// 讨论区作者（GitHub 用户）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadDiscussionAuthor {
    pub login: String,
    pub avatar_url: String,
    pub html_url: String,
}

/// GitHub Discussions 表情回应分组（`content` 为 GitHub `ReactionContent` 枚举值）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadReactionGroup {
    pub content: String,
    pub count: u64,
    pub viewer_has_reacted: bool,
}

/// 讨论评论（一级评论含二级 `replies`，二级回复的 `replies` 恒为空）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LaunchpadDiscussionComment {
    /// Core-resolved total on a creation receipt. Missing means unknown, not a delta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comments_total: Option<u64>,
    /// Internal lower bound from the visible page, never an exact UI count.
    #[serde(skip)]
    pub comments_minimum: u64,
    pub id: String,
    pub body: String,
    pub created_at: String,
    pub author_association: String,
    pub author: Option<LaunchpadDiscussionAuthor>,
    pub upvote_count: u64,
    pub viewer_has_upvoted: bool,
    #[serde(default)]
    pub reaction_groups: Vec<LaunchpadReactionGroup>,
    pub replies: Vec<LaunchpadDiscussionComment>,
}

/// `get_launchpad_discussion` 响应。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LaunchpadDiscussionDetail {
    pub id: String,
    pub number: u64,
    pub title: String,
    pub body: String,
    pub url: String,
    pub created_at: String,
    pub locked: bool,
    pub closed: bool,
    pub author: Option<LaunchpadDiscussionAuthor>,
    pub category_name: String,
    pub upvote_count: u64,
    pub viewer_has_upvoted: bool,
    pub viewer_can_upvote: bool,
    pub viewer_can_comment: bool,
    pub auth_required_for_write: bool,
    /// 含所有二级回复；无可信总数时为 None，不能用当前页合计覆盖。
    pub comments_total: Option<u64>,
    /// Internal lower bound from the visible page, never an exact UI count.
    #[serde(skip)]
    pub comments_minimum: u64,
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
    #[serde(default)]
    pub reaction_groups: Vec<LaunchpadReactionGroup>,
    pub comments: Vec<LaunchpadDiscussionComment>,
    pub is_stale: bool,
}

/// 顶帖实现通道：`upvote`（原生 Discussion Upvote）或 `reaction`（👍 Reaction 兜底）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchpadVoteMode {
    Upvote,
    Reaction,
}

/// `toggle_launchpad_upvote` 响应。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadUpvoteResult {
    pub subject_id: String,
    pub upvote_count: u64,
    pub viewer_has_upvoted: bool,
    pub mode: LaunchpadVoteMode,
}

/// 表情回执；只有确认主帖 👍 兼作顶帖时才带回顶帖结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadReactionResult {
    pub reaction_groups: Vec<LaunchpadReactionGroup>,
    pub topic_vote: Option<LaunchpadUpvoteResult>,
}

/// 应用内投稿预检检查项键枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreflightCheckKey {
    Coord,
    Duplicate,
    License,
    Release,
    Icon,
}

/// 应用内投稿预检状态枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreflightCheckStatus {
    Pass,
    Warn,
    Fail,
}

/// 应用内投稿预检单项状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightCheckItem {
    pub key: PreflightCheckKey,
    pub status: PreflightCheckStatus,
    pub detail: String,
}

/// `preflight_launchpad_submission` 响应（全字段 snake_case）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchpadPreflightResult {
    /// Unix 秒，达到此刻后需重新核验。
    pub expires_at: i64,
    pub ok: bool,
    pub canonical_id: String,
    pub forge: String,
    pub forge_host: String,
    pub owner: String,
    pub repo: String,
    pub repo_name: String,
    pub description: String,
    pub homepage: Option<String>,
    pub license: String,
    pub latest_version: String,
    pub platforms: Vec<String>,
    pub installable_asset_count: usize,
    pub has_checksum_manifest: bool,
    pub resolved_icon_url: String,
    pub stars: u64,
    pub forks: u64,
    pub maker_avatar_url: String,
    pub already_in_launchpad: bool,
    pub already_in_catalog: bool,
    pub checks: Vec<PreflightCheckItem>,
}
/// Stable view order, with time supplied by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaunchpadSortMode {
    #[default]
    Recommended,
    Latest,
    Discussions,
}

impl LaunchpadSortMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Recommended => "recommended",
            Self::Latest => "latest",
            Self::Discussions => "discussions",
        }
    }
}

const DAY_MS: f64 = 86_400_000.0;

pub fn days_since_launch(launched_at: &str, now_ms: f64) -> Option<u64> {
    let launched = crate::date_utils::parse_iso_timestamp_ms(launched_at)? as f64;
    Some(((now_ms - launched).max(0.0) / DAY_MS).floor() as u64)
}

fn launch_time(entry: &LaunchpadEntry) -> i64 {
    crate::date_utils::parse_iso_timestamp_ms(&entry.launched_at).unwrap_or(0)
}

fn hot_score(entry: &LaunchpadEntry, launched_ms: i64, now_ms: f64) -> f64 {
    let age_days = ((now_ms - launched_ms as f64) / DAY_MS).max(0.0);
    let numerator = 10.0
        + 3.0 * (entry.discussion_upvotes as f64).ln_1p()
        + 2.5 * (entry.discussion_comments_count.unwrap_or_default() as f64).ln_1p()
        + 2.0 * (entry.stars_7d_delta.max(0) as f64).ln_1p()
        + 0.5 * (entry.summary.core.stars as f64).ln_1p();
    numerator / (1.0 + age_days / 7.0).powf(1.2)
}

/// Sort a view without mutating feed metadata or reparsing dates in the comparator.
pub fn sort_launchpad_entries(
    items: &[LaunchpadEntry],
    mode: LaunchpadSortMode,
    now_ms: f64,
) -> Vec<LaunchpadEntry> {
    let mut rows = items
        .iter()
        .map(|entry| {
            let launched = launch_time(entry);
            let id = entry.summary.core.id.trim().to_ascii_lowercase();
            let hot = if mode == LaunchpadSortMode::Recommended {
                hot_score(entry, launched, now_ms)
            } else {
                0.0
            };
            let discussion = u128::from(entry.discussion_comments_count.unwrap_or_default()) * 2
                + u128::from(entry.discussion_upvotes);
            (entry, id, launched, hot, discussion)
        })
        .collect::<Vec<_>>();
    rows.sort_by(|a, b| {
        let order = match mode {
            LaunchpadSortMode::Latest => {
                b.2.cmp(&a.2)
                    .then_with(|| b.0.summary.core.stars.cmp(&a.0.summary.core.stars))
            }
            LaunchpadSortMode::Discussions => b.4.cmp(&a.4).then_with(|| b.2.cmp(&a.2)),
            LaunchpadSortMode::Recommended => b.3.total_cmp(&a.3).then_with(|| b.2.cmp(&a.2)),
        };
        order.then_with(|| a.1.cmp(&b.1))
    });
    rows.into_iter().map(|row| row.0.clone()).collect()
}

/// 旧清单可以省略链接。提供链接时必须与同一个讨论完全对应。
pub fn discussion_binding(repo: &str, number: u64, url: &str) -> bool {
    let valid = |part: &str| {
        !part.is_empty()
            && part != "."
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    };
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    if !valid(owner)
        || !valid(name)
        || repo.contains("..")
        || !(1..=i32::MAX as u64).contains(&number)
    {
        return false;
    }
    url.is_empty()
        || url
            .strip_suffix('/')
            .unwrap_or(url)
            .eq_ignore_ascii_case(&format!("https://github.com/{repo}/discussions/{number}"))
}

impl LaunchpadEntry {
    /// 是否绑定了讨论主题。
    pub fn has_discussion(&self) -> bool {
        discussion_binding(
            &self.discussion_repo,
            self.discussion_number,
            &self.discussion_url,
        )
    }
}

/// 广场页内筛选；置顶与新品流用同一份条件。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct LaunchpadFilter {
    /// 以空白分隔的多个词须全部命中。
    pub query: String,
    /// 标准分类键；空串表示全部分类。
    pub category: String,
}

impl LaunchpadFilter {
    pub fn is_active(&self) -> bool {
        !self.category.is_empty() || !self.query.trim().is_empty()
    }

    pub fn matches(&self, entry: &LaunchpadEntry) -> bool {
        let core = &entry.summary.core;
        if !self.category.is_empty() && core.category != self.category {
            return false;
        }
        let query = self.query.to_lowercase();
        if query.trim().is_empty() {
            return true;
        }
        let text = [
            core.name.as_str(),
            &core.owner,
            &core.repo,
            &core.description,
            core.description_en.as_deref().unwrap_or_default(),
            &entry.maker_note,
            entry.maker_note_en.as_deref().unwrap_or_default(),
            &entry.maker.login,
        ]
        .join("\n")
        .to_lowercase();
        query.split_whitespace().all(|word| text.contains(word))
    }
}
