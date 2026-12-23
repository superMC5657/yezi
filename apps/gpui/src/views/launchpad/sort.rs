//! Thin GPUI view adapter for the shared Launchpad sort.

pub use yezi_core::launchpad::{
    days_since_launch, sort_launchpad_entries as sort_launchpad_items, LaunchpadSortMode,
};

pub fn normalize_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

pub fn current_epoch_ms() -> f64 {
    crate::utils::time::now_epoch_ms() as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::date_utils::parse_iso_timestamp_ms;
    use yezi_core::launchpad::{LaunchpadEntry, LaunchpadMaker};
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
                released_at: None,
                alternatives: Vec::new(),
            },
        };
        LaunchpadEntry {
            summary,
            maker_note: "Handy tool".to_string(),
            maker_note_en: None,
            qq_group_url: None,
            discord_invite_url: None,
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
            discussion_comments_count: Some(comments),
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
        let now_ms = parse_iso_timestamp_ms("2026-04-10T00:00:00Z").unwrap() as f64;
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
