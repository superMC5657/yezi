//! 广场投稿向导表单校验、GitHub Issue URL 拼接与实时卡片预览构造（对标 `main:src/utils/launchpadSubmit.ts`）。

use yezi_core::config::get_project_config;
use yezi_core::launchpad::{LaunchpadEntry, LaunchpadMaker, LaunchpadPreflightResult};
use yezi_core::models::{AppCore, AppSummary};
use yezi_core::oauth::OAuthUser;

pub const MAKER_NOTE_MAX_LENGTH: usize = 140;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaunchpadCategoryKey {
    #[default]
    Dev,
    System,
    Network,
    Media,
    Security,
    Graphics,
    Office,
    Reading,
    Ops,
    Games,
}

impl LaunchpadCategoryKey {
    pub const ALL: [Self; 10] = [
        Self::Dev,
        Self::System,
        Self::Network,
        Self::Media,
        Self::Security,
        Self::Graphics,
        Self::Office,
        Self::Reading,
        Self::Ops,
        Self::Games,
    ];

    pub const fn as_key(self) -> &'static str {
        match self {
            Self::Dev => "dev",
            Self::System => "system",
            Self::Network => "network",
            Self::Media => "media",
            Self::Security => "security",
            Self::Graphics => "graphics",
            Self::Office => "office",
            Self::Reading => "reading",
            Self::Ops => "ops",
            Self::Games => "games",
        }
    }

    pub const fn issue_option_label(self) -> &'static str {
        match self {
            Self::Dev => "dev — 开发编程 / Developer tools",
            Self::System => "system — 系统实用 / System utilities",
            Self::Network => "network — 网络工具 / Networking",
            Self::Media => "media — 影音播放 / Media",
            Self::Security => "security — 安全加密 / Security",
            Self::Graphics => "graphics — 图形创作 / Graphics",
            Self::Office => "office — 办公协同 / Productivity",
            Self::Reading => "reading — 阅读学习 / Reading",
            Self::Ops => "ops — 运维部署 / DevOps",
            Self::Games => "games — 休闲游戏 / Games",
        }
    }

    pub const fn zh_name(self) -> &'static str {
        match self {
            Self::Dev => "开发编程",
            Self::System => "系统实用",
            Self::Network => "网络工具",
            Self::Media => "影音播放",
            Self::Security => "安全加密",
            Self::Graphics => "图形创作",
            Self::Office => "办公协同",
            Self::Reading => "阅读学习",
            Self::Ops => "运维部署",
            Self::Games => "休闲游戏",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LaunchpadTier {
    #[default]
    Free,
    Spotlight7d,
    Spotlight14d,
    Spotlight30d,
}

impl LaunchpadTier {
    pub const ALL: [Self; 4] = [
        Self::Free,
        Self::Spotlight7d,
        Self::Spotlight14d,
        Self::Spotlight30d,
    ];

    pub const fn issue_option_label(self) -> &'static str {
        match self {
            Self::Free => "free — 免费加入「最新上架」新品池 / Free listing in Recent Launches",
            Self::Spotlight7d => {
                "spotlight-7d — 申请顶部「置顶推荐」7 天赞助位 / Spotlight for 7 days"
            }
            Self::Spotlight14d => {
                "spotlight-14d — 申请顶部「置顶推荐」14 天赞助位 / Spotlight for 14 days"
            }
            Self::Spotlight30d => {
                "spotlight-30d — 申请顶部「置顶推荐」30 天赞助位 / Spotlight for 30 days"
            }
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Free => "launchpad.wizard.tier_free",
            Self::Spotlight7d => "launchpad.wizard.tier_spotlight_7d",
            Self::Spotlight14d => "launchpad.wizard.tier_spotlight_14d",
            Self::Spotlight30d => "launchpad.wizard.tier_spotlight_30d",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MakerNoteError {
    Empty,
    Newline,
    TooLong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MakerNoteValidation {
    pub ok: bool,
    pub sanitized: String,
    pub length: usize,
    pub error: Option<MakerNoteError>,
}

/// 折叠换行为空格并规范连续空白。
pub fn sanitize_maker_note(raw: &str) -> String {
    raw.replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn validate_maker_note_core(raw: &str, required: bool) -> MakerNoteValidation {
    let has_newline = raw.contains('\r') || raw.contains('\n');
    let sanitized = sanitize_maker_note(raw);
    let length = raw.trim().chars().count();
    let error = if has_newline {
        Some(MakerNoteError::Newline)
    } else if required && length == 0 {
        Some(MakerNoteError::Empty)
    } else if length > MAKER_NOTE_MAX_LENGTH {
        Some(MakerNoteError::TooLong)
    } else {
        None
    };
    MakerNoteValidation {
        ok: error.is_none(),
        sanitized,
        length,
        error,
    }
}

pub fn validate_maker_note(raw: &str) -> MakerNoteValidation {
    validate_maker_note_core(raw, true)
}

pub fn validate_maker_note_en(raw: &str) -> MakerNoteValidation {
    validate_maker_note_core(raw, false)
}

pub fn validate_custom_icon_url(raw: &str) -> Result<String, &'static str> {
    let clean = raw.trim();
    if clean.is_empty() {
        return Ok(String::new());
    }
    let lower = clean.to_ascii_lowercase();
    if !lower.starts_with("https://") || clean.chars().any(char::is_whitespace) || clean.len() <= 8
    {
        return Err("invalid_https");
    }
    Ok(clean.to_string())
}

/// 归一化仓库地址为标准 `https://<host>/<owner>/<repo>`。
pub fn resolve_issue_repo_url(
    raw_input: &str,
    preflight: Option<&LaunchpadPreflightResult>,
) -> String {
    if let Some(pf) = preflight {
        if !pf.owner.is_empty() && !pf.repo.is_empty() {
            let host = if pf.forge_host.is_empty() {
                "github.com"
            } else {
                pf.forge_host.as_str()
            };
            return format!("https://{host}/{}/{}", pf.owner, pf.repo);
        }
    }
    let trimmed = raw_input.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        let with_https = if lower.starts_with("http://") {
            format!("https://{}", &trimmed[7..])
        } else {
            trimmed.to_string()
        };
        return with_https
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .to_string();
    }
    let cleaned = trimmed.trim_start_matches('@');
    if let Some((owner, repo)) = cleaned.split_once('/') {
        let o = owner.trim();
        let r = repo.trim().trim_end_matches(".git").trim_end_matches('/');
        if !o.is_empty() && !r.is_empty() && !r.contains('/') {
            return format!("https://github.com/{o}/{r}");
        }
    }
    trimmed.to_string()
}

pub struct LaunchpadSubmitForm<'a> {
    pub repo_url: &'a str,
    pub app_name: &'a str,
    pub category: LaunchpadCategoryKey,
    pub maker_note: &'a str,
    pub maker_note_en: &'a str,
    pub launch_tier: LaunchpadTier,
    pub custom_icon_url: &'a str,
}

/// 按 `submit-launchpad.yml` 字段 ID 构造编码后的 GitHub Issue Form URL。
pub fn build_launchpad_issue_url(
    base_issue_url: Option<&str>,
    form: &LaunchpadSubmitForm<'_>,
) -> String {
    let cfg = get_project_config();
    let base = base_issue_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(cfg.launchpad.submit_issue_url.as_str());

    let clean_name = form.app_name.trim();
    let clean_repo = form.repo_url.trim();
    let clean_note = sanitize_maker_note(form.maker_note);
    let clean_note_en = sanitize_maker_note(form.maker_note_en);
    let clean_icon = form.custom_icon_url.trim();

    let mut params = Vec::new();
    if !base.contains("template=") {
        params.push(("template", "submit-launchpad.yml".to_string()));
    }
    params.push(("title", format!("[Launchpad] {clean_name}")));
    params.push(("repo_url", clean_repo.to_string()));
    params.push(("app_name", clean_name.to_string()));
    params.push(("category", form.category.issue_option_label().to_string()));
    params.push(("maker_note", clean_note));
    if !clean_note_en.is_empty() {
        params.push(("maker_note_en", clean_note_en));
    }
    params.push((
        "launch_tier",
        form.launch_tier.issue_option_label().to_string(),
    ));
    if !clean_icon.is_empty() {
        params.push(("custom_icon_url", clean_icon.to_string()));
    }

    let query = params
        .into_iter()
        .map(|(k, v)| format!("{k}={}", urlencoding::encode(&v)))
        .collect::<Vec<_>>()
        .join("&");
    let sep = if base.contains('?') { '&' } else { '?' };
    format!("{base}{sep}{query}")
}

/// 构造用于 `<LaunchpadCard>` 实时预览的 `LaunchpadEntry`。
pub fn build_preview_launchpad_entry(
    form: &LaunchpadSubmitForm<'_>,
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
        validate_custom_icon_url(form.custom_icon_url).unwrap_or_default()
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
                category_name: form.category.zh_name().to_string(),
                is_verified: false,
                source: None,
                status: None,
                homepage: preflight.and_then(|p| p.homepage.clone()),
                platforms: preflight.map(|p| p.platforms.clone()).unwrap_or_default(),
                is_cataloged: Some(preflight.is_some_and(|p| p.already_in_catalog)),
                added_at: None,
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
        maker_note: sanitize_maker_note(form.maker_note),
        maker_note_en: {
            let en = sanitize_maker_note(form.maker_note_en);
            (!en.is_empty()).then_some(en)
        },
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
        launched_at: "2026-01-01T00:00:00Z".to_string(),
        latest_release_at: None,
        stars_7d_delta: 0,
        discussion_repo: cfg.launchpad.discussions_repo.clone(),
        discussion_number: 0,
        discussion_node_id: None,
        discussion_url: String::new(),
        discussion_comments_count: 0,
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

    #[test]
    fn launchpad_submit_validators_and_issue_url_work() {
        assert_eq!(validate_maker_note("").error, Some(MakerNoteError::Empty));
        assert_eq!(
            validate_maker_note("line1\nline2").error,
            Some(MakerNoteError::Newline)
        );
        assert_eq!(
            validate_maker_note(&"a".repeat(141)).error,
            Some(MakerNoteError::TooLong)
        );
        assert!(validate_maker_note("Fast CLI tool").ok);
        assert!(validate_maker_note_en("").ok);
        assert!(validate_custom_icon_url("").is_ok());
        assert!(validate_custom_icon_url("http://insecure.com/i.png").is_err());
        assert!(validate_custom_icon_url("https://acme.dev/i.png").is_ok());

        let repo = resolve_issue_repo_url("acme/demo.git", None);
        assert_eq!(repo, "https://github.com/acme/demo");

        let url = build_launchpad_issue_url(
            Some("https://github.com/org/lp/issues/new"),
            &LaunchpadSubmitForm {
                repo_url: &repo,
                app_name: "Demo",
                category: LaunchpadCategoryKey::Dev,
                maker_note: "Handy tool",
                maker_note_en: "",
                launch_tier: LaunchpadTier::Free,
                custom_icon_url: "",
            },
        );
        assert!(url.contains("template=submit-launchpad.yml"));
        assert!(url.contains("app_name=Demo"));
        assert!(url.contains("repo_url=https%3A%2F%2Fgithub.com%2Facme%2Fdemo"));
    }
}
