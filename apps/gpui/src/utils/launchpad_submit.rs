//! 广场投稿向导本地化与实时卡片预览。

use yezi_core::config::get_project_config;
use yezi_core::launchpad::{LaunchpadEntry, LaunchpadMaker, LaunchpadPreflightResult};
use yezi_core::models::{AppCore, AppSummary};
use yezi_core::oauth::OAuthUser;

pub use yezi_core::launchpad::submission::{
    sanitize_maker_note, validate_custom_icon_url, validate_maker_note, validate_maker_note_en,
    LaunchpadCategoryKey, LaunchpadSubmitForm, LaunchpadTier, MAKER_NOTE_MAX_LENGTH,
};

fn zh_name(category: LaunchpadCategoryKey) -> &'static str {
    match category {
        LaunchpadCategoryKey::Dev => "开发编程",
        LaunchpadCategoryKey::System => "系统实用",
        LaunchpadCategoryKey::Network => "网络工具",
        LaunchpadCategoryKey::Media => "影音播放",
        LaunchpadCategoryKey::Security => "安全加密",
        LaunchpadCategoryKey::Graphics => "图形创作",
        LaunchpadCategoryKey::Office => "办公协同",
        LaunchpadCategoryKey::Reading => "阅读学习",
        LaunchpadCategoryKey::Ops => "运维部署",
        LaunchpadCategoryKey::Games => "休闲游戏",
    }
}

pub fn tier_label_key(tier: LaunchpadTier) -> &'static str {
    match tier {
        LaunchpadTier::Free => "launchpad.wizard.tier_free",
        LaunchpadTier::Spotlight7d => "launchpad.wizard.tier_spotlight_7d",
        LaunchpadTier::Spotlight14d => "launchpad.wizard.tier_spotlight_14d",
        LaunchpadTier::Spotlight30d => "launchpad.wizard.tier_spotlight_30d",
    }
}

/// 构造用于 `<LaunchpadCard>` 实时预览的 `LaunchpadEntry`。
pub fn build_preview_launchpad_entry(
    form: &LaunchpadSubmitForm,
    preflight: Option<&LaunchpadPreflightResult>,
    oauth_user: Option<&OAuthUser>,
) -> LaunchpadEntry {
    let cfg = get_project_config();
    let owner = preflight
        .map(|p| p.owner.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| oauth_user.map(|u| u.login.as_str()))
        .unwrap_or("maker")
        .to_string();
    let repo = preflight
        .map(|p| p.repo.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("open-app")
        .to_string();
    let id = preflight
        .map(|p| p.canonical_id.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{owner}/{repo}").to_lowercase());
    let name = if !form.app_name.trim().is_empty() {
        form.app_name.trim().to_string()
    } else if let Some(pf) = preflight {
        pf.repo_name.clone()
    } else {
        repo.clone()
    };
    let icon = if let Some(pf) = preflight {
        pf.resolved_icon_url.clone()
    } else {
        validate_custom_icon_url(&form.custom_icon_url).unwrap_or_default()
    };
    let pinned = form.launch_tier != LaunchpadTier::Free;
    let forge_host = preflight
        .map(|p| p.forge_host.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("github.com")
        .to_string();

    LaunchpadEntry {
        summary: AppSummary {
            core: AppCore {
                id,
                name,
                owner: owner.clone(),
                repo,
                icon,
                icon_bg: String::new(),
                description: preflight.map(|p| p.description.clone()).unwrap_or_default(),
                description_en: None,
                stars: preflight.map(|p| p.stars).unwrap_or(0),
                forks: preflight.map(|p| p.forks).unwrap_or(0),
                license: preflight
                    .map(|p| p.license.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "MIT".to_string()),
                latest_version: preflight
                    .map(|p| p.latest_version.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "v0.1.0".to_string()),
                category: form.category.as_key().to_string(),
                category_name: zh_name(form.category).to_string(),
                is_verified: false,
                source: None,
                status: None,
                homepage: preflight.and_then(|p| p.homepage.clone()),
                platforms: preflight.map(|p| p.platforms.clone()).unwrap_or_default(),
                is_cataloged: Some(preflight.is_some_and(|p| p.already_in_catalog)),
                added_at: None,
                released_at: None,
                alternatives: Vec::new(),
                forge: Some(
                    preflight
                        .map(|p| p.forge.clone())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "github".to_string()),
                ),
                forge_host: Some(forge_host.clone()),
            },
        },
        maker_note: sanitize_maker_note(&form.maker_note),
        maker_note_en: {
            let en = sanitize_maker_note(&form.maker_note_en);
            (!en.is_empty()).then_some(en)
        },
        qq_group_url: None,
        discord_invite_url: None,
        maker: LaunchpadMaker {
            login: owner.clone(),
            name: None,
            avatar_url: preflight
                .map(|p| p.maker_avatar_url.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| oauth_user.map(|u| u.avatar_url.clone()))
                .unwrap_or_default(),
            html_url: format!("https://{forge_host}/{owner}"),
        },
        launched_at: time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_else(|_| "1970-01-01T00:00:00Z".into()),
        latest_release_at: None,
        stars_7d_delta: 0,
        discussion_repo: cfg.launchpad.discussions_repo.clone(),
        discussion_number: 0,
        discussion_node_id: None,
        discussion_url: String::new(),
        discussion_comments_count: None,
        discussion_upvotes: 0,
        is_pinned: pinned,
        pin_until: None,
        pin_tier: pinned.then(|| "sponsor".to_string()),
        viewer_has_starred: false,
        viewer_has_upvoted: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::{format_description::well_known::Rfc3339, OffsetDateTime, UtcOffset};

    #[test]
    fn preview_entry_uses_current_utc_iso_timestamp() {
        let before = OffsetDateTime::now_utc();
        let entry = build_preview_launchpad_entry(&LaunchpadSubmitForm::default(), None, None);
        let after = OffsetDateTime::now_utc();
        let shown = OffsetDateTime::parse(&entry.launched_at, &Rfc3339).unwrap();
        assert_eq!(shown.offset(), UtcOffset::UTC);
        assert!(entry.launched_at.ends_with('Z'));
        assert!(
            before <= shown && shown <= after,
            "outdated preview: {}",
            entry.launched_at
        );
    }
}
