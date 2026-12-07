//! 广场排序与时间解析工具（严格对齐 `sortLaunchpad.ts` 公式）。

use yezi_core::launchpad::LaunchpadEntry;

const DAY_MS: f64 = 86_400_000.0;

pub fn normalize_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

/// 广场三档确定性排序模式。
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

/// 将 ISO-8601 / RFC-3339 日期字符串（`YYYY-MM-DD...`）解析为 Unix 毫秒时间戳。
pub fn parse_iso_timestamp_ms(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.len() < 10 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year: i64 = trimmed[0..4].parse().ok()?;
    let month: u32 = trimmed[5..7].parse().ok()?;
    let day: u32 = trimmed[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hour, min, sec) = if trimmed.len() >= 19
        && (bytes[10] == b'T' || bytes[10] == b't' || bytes[10] == b' ')
        && bytes[13] == b':'
        && bytes[16] == b':'
    {
        let h: i64 = trimmed[11..13].parse().ok()?;
        let m: i64 = trimmed[14..16].parse().ok()?;
        let s: i64 = trimmed[17..19].parse().ok()?;
        (h, m, s)
    } else {
        (0, 0, 0)
    };
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3600 + min * 60 + sec;
    Some((secs as f64) * 1000.0)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// 当前系统 Unix 毫秒时间戳。
pub fn current_epoch_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// 计算发布距今自然天数。
pub fn days_since_launch(launched_at: &str, now_ms: f64) -> Option<u64> {
    let launched = parse_iso_timestamp_ms(launched_at)?;
    if now_ms <= launched {
        return Some(0);
    }
    Some(((now_ms - launched) / DAY_MS).floor() as u64)
}

fn launched_ms(entry: &LaunchpadEntry) -> f64 {
    parse_iso_timestamp_ms(&entry.launched_at).unwrap_or(0.0)
}

/// 按首发时间衰减的推荐热度分（精确对齐 `sortLaunchpad.ts`）。
pub fn launchpad_hot_score(entry: &LaunchpadEntry, now_ms: f64) -> f64 {
    let age_days = ((now_ms - launched_ms(entry)) / DAY_MS).max(0.0);
    let numerator = 10.0
        + 3.0 * (entry.discussion_upvotes as f64).ln_1p()
        + 2.5 * (entry.discussion_comments_count as f64).ln_1p()
        + 2.0 * (entry.stars_7d_delta.max(0) as f64).ln_1p()
        + 0.5 * (entry.summary.core.stars as f64).ln_1p();
    numerator / (1.0 + age_days / 7.0).powf(1.2)
}

fn discussion_heat(entry: &LaunchpadEntry) -> u64 {
    entry
        .discussion_comments_count
        .saturating_mul(2)
        .saturating_add(entry.discussion_upvotes)
}

/// 三档确定性排序（不改变集合大小与元素内容）。
pub fn sort_launchpad_items(
    items: &[LaunchpadEntry],
    mode: LaunchpadSortMode,
    now_ms: f64,
) -> Vec<LaunchpadEntry> {
    let mut out = items.to_vec();
    match mode {
        LaunchpadSortMode::Latest => {
            out.sort_by(|a, b| {
                launched_ms(b)
                    .total_cmp(&launched_ms(a))
                    .then_with(|| b.summary.core.stars.cmp(&a.summary.core.stars))
                    .then_with(|| {
                        normalize_id(&a.summary.core.id).cmp(&normalize_id(&b.summary.core.id))
                    })
            });
        }
        LaunchpadSortMode::Discussions => {
            out.sort_by(|a, b| {
                discussion_heat(b)
                    .cmp(&discussion_heat(a))
                    .then_with(|| launched_ms(b).total_cmp(&launched_ms(a)))
                    .then_with(|| {
                        normalize_id(&a.summary.core.id).cmp(&normalize_id(&b.summary.core.id))
                    })
            });
        }
        LaunchpadSortMode::Recommended => {
            out.sort_by(|a, b| {
                launchpad_hot_score(b, now_ms)
                    .total_cmp(&launchpad_hot_score(a, now_ms))
                    .then_with(|| launched_ms(b).total_cmp(&launched_ms(a)))
                    .then_with(|| {
                        normalize_id(&a.summary.core.id).cmp(&normalize_id(&b.summary.core.id))
                    })
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::launchpad::LaunchpadMaker;
    use yezi_core::models::{AppCore, AppSummary};

    fn make_entry(
        id: &str,
        launched_at: &str,
        stars: u64,
        stars_7d_delta: i64,
        upvotes: u64,
        comments: u64,
    ) -> LaunchpadEntry {
        let mut parts = id.split('/');
        let summary = AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: id.to_string(),
                description_en: None,
                owner: parts.next().unwrap_or("maker").to_string(),
                repo: parts.next().unwrap_or("app").to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: String::new(),
                stars,
                forks: 0,
                license: String::new(),
                latest_version: String::new(),
                category: String::new(),
                category_name: String::new(),
                is_verified: false,
                forge: None,
                forge_host: None,
                homepage: None,
                platforms: Vec::new(),
                is_cataloged: None,
                source: None,
                status: None,
                added_at: None,
                alternatives: Vec::new(),
            },
        };
        LaunchpadEntry {
            summary,
            maker_note: "Handy tool".to_string(),
            maker_note_en: None,
            maker: LaunchpadMaker {
                login: "maker".to_string(),
                name: None,
                avatar_url: String::new(),
                html_url: String::new(),
            },
            launched_at: launched_at.to_string(),
            latest_release_at: None,
            stars_7d_delta,
            discussion_repo: "yezi/discussions".to_string(),
            discussion_number: 1,
            discussion_node_id: None,
            discussion_url: String::new(),
            discussion_comments_count: comments,
            discussion_upvotes: upvotes,
            is_pinned: false,
            pin_until: None,
            pin_tier: None,
            viewer_has_starred: false,
            viewer_has_upvoted: false,
        }
    }

    #[test]
    fn sort_launchpad_items_supports_all_three_deterministic_modes() {
        let now_ms = parse_iso_timestamp_ms("2026-04-10T00:00:00Z").unwrap();
        let older_hot = make_entry("a/older-hot", "2026-04-08T00:00:00Z", 500, 120, 40, 20);
        let newer_quiet = make_entry("b/newer-quiet", "2026-04-10T00:00:00Z", 50, 5, 1, 0);
        let chatted = make_entry("c/chatted", "2026-04-01T00:00:00Z", 80, 10, 5, 50);

        let items = vec![older_hot, newer_quiet, chatted];

        let latest = sort_launchpad_items(&items, LaunchpadSortMode::Latest, now_ms);
        assert_eq!(
            latest
                .iter()
                .map(|e| e.summary.core.id.as_str())
                .collect::<Vec<_>>(),
            vec!["b/newer-quiet", "a/older-hot", "c/chatted"]
        );

        let discussions = sort_launchpad_items(&items, LaunchpadSortMode::Discussions, now_ms);
        assert_eq!(
            discussions
                .iter()
                .map(|e| e.summary.core.id.as_str())
                .collect::<Vec<_>>(),
            vec!["c/chatted", "a/older-hot", "b/newer-quiet"]
        );

        let recommended = sort_launchpad_items(&items, LaunchpadSortMode::Recommended, now_ms);
        assert_eq!(recommended[0].summary.core.id, "a/older-hot");
    }
}
