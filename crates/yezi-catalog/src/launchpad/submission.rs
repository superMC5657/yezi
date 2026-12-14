//! 广场投稿的纯表单规则。仓库与最终图标仅来自当前预检结果，不重做解析或网络请求。

use super::{sanitize_icon, LaunchpadPreflightResult};
use serde::Deserialize;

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
}

impl LaunchpadSubmitForm {
    pub fn is_valid(&self) -> bool {
        !self.repo_url.trim().is_empty()
            && !self.app_name.trim().is_empty()
            && validate_maker_note(&self.maker_note).ok
            && validate_maker_note_en(&self.maker_note_en).ok
            && validate_custom_icon_url(&self.custom_icon_url).is_ok()
    }
}

/// 只传递构造 Issue 所需的预检字段，不回传整份仓库元数据和检查报告。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchpadIssueTarget {
    pub ok: bool,
    pub forge_host: String,
    pub owner: String,
    pub repo: String,
    pub resolved_icon_url: String,
}

impl From<&LaunchpadPreflightResult> for LaunchpadIssueTarget {
    fn from(result: &LaunchpadPreflightResult) -> Self {
        Self {
            ok: result.ok,
            forge_host: result.forge_host.clone(),
            owner: result.owner.clone(),
            repo: result.repo.clone(),
            resolved_icon_url: result.resolved_icon_url.clone(),
        }
    }
}

impl LaunchpadIssueTarget {
    pub fn repo_url(&self) -> String {
        let host = if self.forge_host.is_empty() {
            "github.com"
        } else {
            &self.forge_host
        };
        format!("https://{host}/{}/{}", self.owner, self.repo)
    }
}

/// 保留已有模板、无关参数（含多值）与锚点；表单拥有的字段整组替换，包括留空的可选字段。
pub fn build_issue_url(
    base: &str,
    form: &LaunchpadSubmitForm,
    target: &LaunchpadIssueTarget,
) -> Result<String, &'static str> {
    if !target.ok || target.owner.trim().is_empty() || target.repo.trim().is_empty() {
        return Err("preflight_required");
    }
    if !form.is_valid() {
        return Err("invalid_submission");
    }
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
            .append_pair("repo_url", &target.repo_url())
            .append_pair("app_name", name)
            .append_pair("category", form.category.issue_option_label())
            .append_pair("maker_note", &sanitize_maker_note(&form.maker_note))
            .append_pair("launch_tier", form.launch_tier.issue_option_label());
        if !en.is_empty() {
            pairs.append_pair("maker_note_en", &en);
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
