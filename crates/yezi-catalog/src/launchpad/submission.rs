//! 广场投稿的纯表单规则。仓库与最终图标仅来自当前预检结果，不重做解析或网络请求。

use super::{sanitize_icon, LaunchpadPreflightResult};
use serde::Deserialize;
use yezi_model::launchpad_models::{normalize_discord_invite_url, normalize_qq_group_url};

pub const MAKER_NOTE_MAX_LENGTH: usize = 140;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchpadTier {
    #[default]
    Free,
    #[serde(rename = "spotlight-7d")]
    Spotlight7d,
    #[serde(rename = "spotlight-14d")]
    Spotlight14d,
    #[serde(rename = "spotlight-30d")]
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
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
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

    let icon = sanitize_icon(clean);
    if icon.is_empty() || icon.chars().any(char::is_whitespace) {
        return Err("invalid_https");
    }
    Ok(icon)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchpadSubmitForm {
    pub repo_url: String,
    pub app_name: String,
    pub category: LaunchpadCategoryKey,
    pub maker_note: String,
    pub maker_note_en: String,
    pub launch_tier: LaunchpadTier,
    pub custom_icon_url: String,
    #[serde(default)]
    pub discord_invite_url: String,
    #[serde(default)]
    pub qq_group_url: String,
}

type OptionalInvite = Result<Option<String>, &'static str>;

fn optional_invite(raw: &str, normalize: fn(&str) -> Option<String>) -> OptionalInvite {
    if raw.trim_matches(' ').is_empty() {
        Ok(None)
    } else {
        normalize(raw).map(Some).ok_or("invalid_submission")
    }
}

#[derive(Debug, serde::Serialize)]
pub struct LaunchpadInviteValidation {
    pub discord_valid: bool,
    pub qq_valid: bool,
}

struct SubmissionInvites {
    discord: OptionalInvite,
    qq: OptionalInvite,
}

impl SubmissionInvites {
    fn parse(discord: &str, qq: &str) -> Self {
        Self {
            discord: optional_invite(discord, normalize_discord_invite_url),
            qq: optional_invite(qq, normalize_qq_group_url),
        }
    }

    fn validation(&self) -> LaunchpadInviteValidation {
        LaunchpadInviteValidation {
            discord_valid: self.discord.is_ok(),
            qq_valid: self.qq.is_ok(),
        }
    }
}

pub fn validate_launchpad_invites(discord: &str, qq: &str) -> LaunchpadInviteValidation {
    SubmissionInvites::parse(discord, qq).validation()
}

impl LaunchpadSubmitForm {
    fn other_fields_valid(&self) -> bool {
        !self.repo_url.trim().is_empty()
            && !self.app_name.trim().is_empty()
            && validate_maker_note(&self.maker_note).ok
            && validate_maker_note_en(&self.maker_note_en).ok
            && validate_custom_icon_url(&self.custom_icon_url).is_ok()
    }

    pub fn validation(&self) -> (bool, LaunchpadInviteValidation) {
        let invites = validate_launchpad_invites(&self.discord_invite_url, &self.qq_group_url);
        let valid = self.other_fields_valid() && invites.discord_valid && invites.qq_valid;
        (valid, invites)
    }

    pub fn is_valid(&self) -> bool {
        self.validation().0
    }
}

/// 只传递构造 Issue 所需的预检字段，不回传整份仓库元数据和检查报告。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchpadIssueTarget {
    pub canonical_id: String,
    pub forge: String,
    pub expires_at: i64,
    pub ok: bool,
    pub forge_host: String,
    pub owner: String,
    pub repo: String,
    pub resolved_icon_url: String,
}

impl From<&LaunchpadPreflightResult> for LaunchpadIssueTarget {
    fn from(result: &LaunchpadPreflightResult) -> Self {
        Self {
            canonical_id: result.canonical_id.clone(),
            forge: result.forge.clone(),
            expires_at: result.expires_at,
            ok: result.ok,
            forge_host: result.forge_host.clone(),
            owner: result.owner.clone(),
            repo: result.repo.clone(),
            resolved_icon_url: result.resolved_icon_url.clone(),
        }
    }
}

impl LaunchpadIssueTarget {
    pub fn matches(&self, candidate: &str) -> bool {
        self.project_url(candidate).is_some()
    }

    fn project_url(&self, candidate: &str) -> Option<String> {
        if !self.ok || self.expires_at <= crate::now_secs() {
            return None;
        }
        let (coord, id) = super::preflight::parse_preflight_coord(candidate)?;
        if id != self.canonical_id
            || coord.forge.as_str() != self.forge
            || !coord.host.eq_ignore_ascii_case(&self.forge_host)
            || coord.owner.to_lowercase() != self.owner.to_lowercase()
            || coord.repo.to_lowercase() != self.repo.to_lowercase()
        {
            return None;
        }
        // 预填保留预检时的路径大小写，且 URL 回读必须指向同一托管源和项目。
        let url = yezi_model::UniversalRepoCoord {
            owner: self.owner.clone(),
            repo: self.repo.clone(),
            ..coord
        }
        .project_url();
        let (_, round_trip) = super::preflight::parse_preflight_coord(&url)?;
        (round_trip == id).then_some(url)
    }
}

/// 保留已有模板、无关参数（含多值）与锚点；表单拥有的字段整组替换，包括留空的可选字段。
pub fn build_issue_url(
    base: &str,
    form: &LaunchpadSubmitForm,
    target: &LaunchpadIssueTarget,
) -> Result<String, &'static str> {
    let repo_url = target
        .project_url(&form.repo_url)
        .ok_or("preflight_required")?;
    if !form.other_fields_valid() {
        return Err("invalid_submission");
    }
    let invites = SubmissionInvites::parse(&form.discord_invite_url, &form.qq_group_url);
    let discord = invites.discord?;
    let qq = invites.qq?;
    let icon = validate_custom_icon_url(&target.resolved_icon_url)?;
    let mut url = reqwest::Url::parse(base.trim()).map_err(|_| "invalid_issue_url")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("invalid_issue_url");
    }

    let keep: Vec<_> = url
        .query_pairs()
        .filter(|(key, _)| {
            !matches!(
                key.as_ref(),
                "title"
                    | "repo_url"
                    | "app_name"
                    | "category"
                    | "maker_note"
                    | "maker_note_en"
                    | "launch_tier"
                    | "custom_icon_url"
                    | "discord_invite_url"
                    | "qq_group_url"
            )
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let name = form.app_name.trim();
    let en = sanitize_maker_note(&form.maker_note_en);
    {
        let mut pairs = url.query_pairs_mut();
        pairs.clear().extend_pairs(&keep);
        if !keep.iter().any(|(k, _)| k == "template") {
            pairs.append_pair("template", "submit-launchpad.yml");
        }
        pairs
            .append_pair("title", &format!("[Launchpad] {name}"))
            .append_pair("repo_url", &repo_url)
            .append_pair("app_name", name)
            .append_pair("category", form.category.issue_option_label())
            .append_pair("maker_note", &sanitize_maker_note(&form.maker_note))
            .append_pair("launch_tier", form.launch_tier.issue_option_label());
        if !en.is_empty() {
            pairs.append_pair("maker_note_en", &en);
        }
        if let Some(url) = discord {
            pairs.append_pair("discord_invite_url", &url);
        }
        if let Some(url) = qq {
            pairs.append_pair("qq_group_url", &url);
        }
        if !icon.is_empty() {
            pairs.append_pair("custom_icon_url", &icon);
        }
    }
    Ok(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fixture {
        base_issue_url: String,
        form: LaunchpadSubmitForm,
        target: LaunchpadIssueTarget,
        query: std::collections::BTreeMap<String, Vec<String>>,
    }

    fn fixture() -> Fixture {
        serde_json::from_str(include_str!(
            "../../../../tests/fixtures/launchpad-submission.json"
        ))
        .unwrap()
    }

    #[test]
    fn issue_target_rejects_missing_expired_and_conflicting_coordinates() {
        let mut f = fixture();
        let rejected = |f: &Fixture| {
            assert_eq!(
                build_issue_url(&f.base_issue_url, &f.form, &f.target),
                Err("preflight_required")
            )
        };
        f.target.expires_at = crate::now_secs();
        rejected(&f);
        f = fixture();
        f.target.forge = "gitea".into();
        rejected(&f);
        f = fixture();
        f.target.canonical_id = "codeberg:acme/stale".into();
        rejected(&f);
        f = fixture();
        f.form.repo_url = "acme/demo".into();
        f.target.canonical_id = "acme/demo".into();
        f.target.forge = "github".into();
        f.target.forge_host.clear();
        rejected(&f);
        f.form.repo_url = "gitlab:team/sub/demo".into();
        f.target.canonical_id = f.form.repo_url.clone();
        f.target.forge = "gitlab".into();
        f.target.forge_host = "gitlab.com/team".into();
        f.target.owner = "sub".into();
        rejected(&f);
    }

    #[test]
    fn issue_project_round_trips_through_the_actual_prefill() {
        let mut f = fixture();
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/launchpad-projects.json"
        ))
        .unwrap();
        for row in cases {
            let Some(id) = row["id"].as_str() else {
                continue;
            };
            f.form.repo_url = row["url"].as_str().unwrap().into();
            let (coord, _) = crate::launchpad::parse_preflight_coord(id).unwrap();
            f.target.forge = coord.forge.as_str().into();
            f.target.canonical_id = id.into();
            f.target.forge_host = coord.host;
            f.target.owner = coord.owner;
            f.target.repo = coord.repo;
            let url = build_issue_url(&f.base_issue_url, &f.form, &f.target).unwrap();
            let parsed = reqwest::Url::parse(&url).unwrap();
            let (_, project) = parsed
                .query_pairs()
                .find(|(key, _)| key == "repo_url")
                .unwrap();
            assert_eq!(
                crate::launchpad::parse_preflight_coord(&project).unwrap().1,
                id
            );
        }
    }

    #[test]
    fn issue_target_must_match_the_candidate_repository() {
        let mut f = fixture();
        for candidate in ["acme/demo", "cb:acme/other", "", "not a repo"] {
            f.form.repo_url = candidate.into();
            assert_eq!(
                build_issue_url(&f.base_issue_url, &f.form, &f.target),
                Err("preflight_required"),
                "{candidate}"
            );
        }
        for candidate in ["cb:acme/demo", "https://codeberg.org/Acme/DEMO.git"] {
            f.form.repo_url = candidate.into();
            assert!(build_issue_url(&f.base_issue_url, &f.form, &f.target).is_ok());
        }
    }

    #[test]
    fn launchpad_submit_decoded_issue_matches_native_contract() {
        let f = fixture();
        let issue = build_issue_url(&f.base_issue_url, &f.form, &f.target).unwrap();
        let url = reqwest::Url::parse(&issue).unwrap();
        assert_eq!(url.fragment(), Some("submit"));
        let mut actual = std::collections::BTreeMap::<String, Vec<String>>::new();
        for (k, v) in url.query_pairs() {
            actual
                .entry(k.into_owned())
                .or_default()
                .push(v.into_owned());
        }
        assert_eq!(actual, f.query);
    }

    #[test]
    fn launchpad_invite_validation_matches_submission_for_each_field() {
        let Fixture {
            mut form,
            target,
            base_issue_url,
            ..
        } = fixture();
        for (discord, qq, expected) in [
            ("", "  ", (true, true)),
            (" HTTPS://DISCORD.GG/Ab-1/ ", "", (true, true)),
            ("", "https://qm.qq.com/q/Q_1", (true, true)),
            ("https://discord.com/invite/Case", "\t", (true, false)),
            (
                "https://qm.qq.com/q/a",
                "https://qm.qq.com/q/b",
                (false, true),
            ),
            (
                "https://discord.gg/",
                "https://qm.qq.com/q/x?y",
                (false, false),
            ),
        ] {
            form.discord_invite_url = discord.into();
            form.qq_group_url = qq.into();
            let result = validate_launchpad_invites(discord, qq);
            assert_eq!((result.discord_valid, result.qq_valid), expected);
            assert_eq!(form.is_valid(), expected.0 && expected.1);
            let issue = build_issue_url(&base_issue_url, &form, &target);
            assert_eq!(issue.is_ok(), form.is_valid());
            if let Ok(issue) = issue {
                assert_eq!(issue.contains("discord_invite_url="), !discord.is_empty());
                assert_eq!(issue.contains("qq_group_url="), !qq.trim().is_empty());
            }
        }
    }

    #[test]
    fn launchpad_submit_optional_invites() {
        let Fixture {
            mut form,
            target,
            base_issue_url,
            ..
        } = fixture();
        form.discord_invite_url = "https://discord.gg/code?redirect=bad".into();
        assert!(build_issue_url(&base_issue_url, &form, &target).is_err());
        form.discord_invite_url.clear();
        form.qq_group_url = "https://discord.gg/other".into();
        assert!(build_issue_url(&base_issue_url, &form, &target).is_err());
        form.qq_group_url = "  ".into();
        let issue = build_issue_url(&base_issue_url, &form, &target).unwrap();
        assert!(!issue.contains("discord_invite_url") && !issue.contains("qq_group_url"));
    }

    #[test]
    fn launchpad_submit_validates_before_assembling() {
        let Fixture {
            mut form,
            mut target,
            ..
        } = fixture();
        let base =
            "https://github.com/acme/forms/issues/new?custom_template=other&custom_icon_url=old";
        target.resolved_icon_url.clear();
        form.maker_note = "🍃".repeat(140);
        let issue = build_issue_url(base, &form, &target).unwrap();
        assert!(issue.contains("&template=submit-launchpad.yml"));
        assert!(!issue.contains("custom_icon_url"));
        form.maker_note.push('中');
        assert!(build_issue_url(base, &form, &target).is_err());
        for invalid in ["", "   ", "a\r\nb"] {
            form.maker_note = invalid.into();
            assert!(build_issue_url(base, &form, &target).is_err());
        }
        form.maker_note = "工具".into();
        for invalid in ["a\r\nb".into(), "🍃".repeat(141)] {
            form.maker_note_en = invalid;
            assert!(build_issue_url(base, &form, &target).is_err());
        }
        form.maker_note_en = "  EN  note  ".into();
        assert!(build_issue_url(base, &form, &target)
            .unwrap()
            .contains("maker_note_en=EN+note"));
        for invalid in ["http://bad.test", "https://bad .test", "https://"] {
            form.custom_icon_url = invalid.into();
            assert!(build_issue_url(base, &form, &target).is_err());
        }
        form.custom_icon_url = "  HTTPS://ok.test/icon.png  ".into();
        assert!(form.is_valid());
        target.ok = false;
        assert!(build_issue_url(base, &form, &target).is_err());
        assert!(validate_custom_icon_url("").is_ok());
    }
}
