//! 广场（Launchpad）领域：清单解析与分流、清单装载与快照降级（`feed`）、讨论脉冲同步
//! （`pulse`）、讨论读写写透（`discussion`）与投稿只读预检（`preflight`）。数据独立存于广场
//! 缓存表与单仓富卡派生缓存（`repo_card_cache`），不写入收录目录（ADR-0029）。

pub mod discussion;
pub mod feed;
pub use yezi_model::launchpad_models as models;
pub mod preflight;
pub mod pulse;
pub mod social;
pub mod submission;

pub use models::{
    LaunchpadDiscussionAuthor, LaunchpadDiscussionComment, LaunchpadDiscussionDetail,
    LaunchpadEntry, LaunchpadFeedResponse, LaunchpadMaker, LaunchpadPreflightResult,
    LaunchpadPulseItem, LaunchpadReactionGroup, LaunchpadReactionResult, LaunchpadUpvoteResult,
    LaunchpadVoteMode, PreflightCheckItem, PreflightCheckKey, PreflightCheckStatus,
    RawLaunchpadItem, RawLaunchpadManifest, RawLaunchpadPin,
};

use models::non_empty;
pub use preflight::{
    evaluate_launchpad_preflight, invalid_coord_preflight_result, parse_preflight_coord,
    LaunchpadPreflightInput, PreflightIconOutcome,
};
use std::collections::{HashMap, HashSet};

/// 顶部置顶推荐坑位硬上限。
pub const SPOTLIGHT_MAX_SLOTS: usize = 4;
pub use yezi_model::launchpad_models::{
    canonical_id, days_since_launch, normalize_platforms, parse_manifest, sanitize_icon,
    sort_launchpad_entries, LaunchpadFilter, LaunchpadSortMode, LAUNCHPAD_MANIFEST_VERSION,
};

/// RFC3339 时间戳转 Unix 秒；无法解析返回 `None`。
pub(crate) fn parse_rfc3339_secs(raw: &str) -> Option<i64> {
    time::OffsetDateTime::parse(raw.trim(), &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|t| t.unix_timestamp())
}

/// 镜像响应严格校验：每条 `id` 必须是合法规范标识，`pinned` 引用必须存在。
pub fn validate_manifest_strict(manifest: &RawLaunchpadManifest) -> Result<(), String> {
    let mut ids = HashSet::new();
    for item in &manifest.items {
        let Some(id) = canonical_id(&item.id) else {
            return Err(format!(
                "清单含非法应用标识: {}",
                crate::log_support::short_reason(&item.id)
            ));
        };
        ids.insert(id);
    }
    for pin in &manifest.pinned {
        let ok = canonical_id(&pin.id).is_some_and(|id| ids.contains(&id));
        if !ok {
            return Err(format!(
                "置顶引用不存在的应用: {}",
                crate::log_support::short_reason(&pin.id)
            ));
        }
    }
    Ok(())
}

fn admit_unique_id(seen: &mut HashSet<String>, raw_id: &str) -> Option<String> {
    let Some(id) = canonical_id(raw_id) else {
        log::debug!(
            target: "launchpad",
            "skip invalid id: {}",
            crate::log_support::short_reason(raw_id)
        );
        return None;
    };
    if !seen.insert(id.clone()) {
        log::debug!(target: "launchpad", "skip duplicate id: {}", id);
        return None;
    }
    Some(id)
}

/// 规整清单：`id` 归一、剥离 `data:` 图标、丢弃非法与重复条目，返回可安全落盘的副本。
pub fn sanitize_manifest(mut manifest: RawLaunchpadManifest) -> RawLaunchpadManifest {
    let mut seen = HashSet::new();
    let mut aliases = HashMap::new();
    manifest.items.retain_mut(|item| {
        // 旧快照的多级 GitLab.com 路径可能以自建主机名开头。仅在完整坐标
        // 能证明是同一项目时消歧，不能把讨论绑定套到同名自建项目上。
        if item.forge.eq_ignore_ascii_case("gitlab")
            && item.forge_host.eq_ignore_ascii_case("gitlab.com")
            && item.owner.contains('/')
            && item
                .id
                .eq_ignore_ascii_case(&format!("gitlab:{}/{}", item.owner, item.repo))
        {
            let Some(id) = canonical_id(&format!("gitlab:gitlab.com/{}/{}", item.owner, item.repo))
            else {
                return false;
            };
            if !item.id.eq_ignore_ascii_case(&id) {
                aliases.insert(item.id.to_ascii_lowercase(), id.clone());
                item.id = id;
            }
        }
        let Some(id) = admit_unique_id(&mut seen, &item.id) else {
            return false;
        };
        item.id = id;
        if !models::discussion_binding(
            &item.discussion_repo,
            item.discussion_number,
            &item.discussion_url,
        ) {
            if !item.discussion_repo.is_empty() || item.discussion_number != 0 {
                item.discussion_url.clear();
            }
            item.discussion_repo.clear();
            item.discussion_number = 0;
            item.discussion_node_id = None;
            item.discussion_comments_count = 0;
            item.discussion_upvotes = 0;
        }
        item.icon = sanitize_icon(&item.icon);
        item.maker.avatar_url = sanitize_icon(&item.maker.avatar_url);
        true
    });
    for pin in &mut manifest.pinned {
        if let Some(id) = aliases.get(&pin.id.to_ascii_lowercase()) {
            pin.id.clone_from(id);
        }
    }
    manifest
}

/// 置顶实时分流：未过期（`pin_until > now_secs`）且存在于 `items` 的置顶按 `(pin_order, id)`
/// 取前 `SPOTLIGHT_MAX_SLOTS` 条进 `spotlight`；过期、溢出与普通条目统一进 `items`
/// （保持清单原序），整页同一 `id` 只出现一次。
pub fn partition_spotlight_and_recent(
    manifest: &RawLaunchpadManifest,
    now_secs: i64,
) -> (Vec<LaunchpadEntry>, Vec<LaunchpadEntry>) {
    let mut seen = HashSet::new();
    let mut by_id: HashMap<String, &RawLaunchpadItem> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for item in &manifest.items {
        let Some(id) = admit_unique_id(&mut seen, &item.id) else {
            continue;
        };
        by_id.insert(id.clone(), item);
        order.push(id);
    }

    let mut active: Vec<(u32, String, &RawLaunchpadPin)> = Vec::new();
    let mut pinned_seen = HashSet::new();
    for pin in &manifest.pinned {
        let Some(id) = canonical_id(&pin.id) else {
            continue;
        };
        if !by_id.contains_key(&id) || !pinned_seen.insert(id.clone()) {
            continue;
        }
        if parse_rfc3339_secs(&pin.pin_until).is_some_and(|until| until > now_secs) {
            active.push((pin.pin_order, id, pin));
        }
    }
    active.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    active.truncate(SPOTLIGHT_MAX_SLOTS);

    let spotlight_ids: HashSet<&String> = active.iter().map(|(_, id, _)| id).collect();
    let spotlight: Vec<LaunchpadEntry> = active
        .iter()
        .map(|(_, id, pin)| {
            let mut entry = item_to_entry(by_id[id], id);
            entry.is_pinned = true;
            entry.pin_until = Some(pin.pin_until.trim().to_string());
            let tier = pin.pin_tier.trim();
            entry.pin_tier = (!tier.is_empty()).then(|| tier.to_string());
            entry
        })
        .collect();
    let items = order
        .iter()
        .filter(|id| !spotlight_ids.contains(id))
        .map(|id| item_to_entry(by_id[id], id))
        .collect();
    (spotlight, items)
}

fn item_to_entry(item: &RawLaunchpadItem, id: &str) -> LaunchpadEntry {
    let summary = item.to_summary(id);
    let discussion_repo = item.discussion_repo.trim().to_string();
    let discussion_url = if item.discussion_url.trim().is_empty()
        && !discussion_repo.is_empty()
        && item.discussion_number > 0
    {
        format!(
            "https://github.com/{}/discussions/{}",
            discussion_repo, item.discussion_number
        )
    } else {
        item.discussion_url.trim().to_string()
    };
    let maker_note = item
        .maker_note
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    LaunchpadEntry {
        summary,
        maker_note,
        maker_note_en: non_empty(&item.maker_note_en),
        qq_group_url: item.qq_group_url.clone(),
        discord_invite_url: item.discord_invite_url.clone(),
        maker: LaunchpadMaker {
            login: item.maker.login.trim().to_string(),
            name: non_empty(&item.maker.name),
            avatar_url: sanitize_icon(&item.maker.avatar_url),
            html_url: item.maker.html_url.trim().to_string(),
        },
        launched_at: item.launched_at.trim().to_string(),
        latest_release_at: non_empty(&item.latest_release_at),
        stars_7d_delta: item.stars_7d_delta.max(0),
        discussion_repo,
        discussion_number: item.discussion_number,
        discussion_node_id: non_empty(&item.discussion_node_id),
        discussion_url,
        discussion_comments_count: item.snapshot_comments_count(),
        discussion_upvotes: item.discussion_upvotes,
        is_pinned: false,
        pin_until: None,
        pin_tier: None,
        viewer_has_starred: false,
        viewer_has_upvoted: false,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "domain_tests.rs"]
mod domain_tests;
