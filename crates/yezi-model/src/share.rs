//! Pure share badge and Markdown collection artifacts. Settings and locale are explicit inputs.

use crate::deeplink::{
    MAX_COLLECTION_APPS, MAX_COLLECTION_NOTE_CHARS, MAX_COLLECTION_TITLE_CHARS, MAX_DEEPLINK_LEN,
};
use crate::homepage::repository_url;
use crate::models::AppSummary;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShareBadgeKind {
    Launchpad,
    #[default]
    Catalog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShareBadgeStyle {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShareBadgeLinkTarget {
    #[default]
    Landing,
    DeepLink,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareBadgeArtifacts {
    pub deep_link_url: String,
    pub landing_url: String,
    pub badge_href: String,
    pub shields_badge_url: String,
    pub markdown_snippet: String,
    pub html_snippet: String,
}

/// 生成 YeZi 原生深链（`yezi://launchpad/{id}` 或 `yezi://app/{id}`）。
pub fn build_deep_link_url(id: &str, kind: ShareBadgeKind) -> String {
    let clean_id = id.trim().trim_start_matches('/');
    let route = match kind {
        ShareBadgeKind::Launchpad => "launchpad",
        ShareBadgeKind::Catalog => "app",
    };
    format!("yezi://{route}/{clean_id}")
}

/// Shields.io 路径段转义：`-` -> `--`、`_` -> `__`、空白 -> `_`，并做百分比编码（段间保留 `%2F`）。
pub fn escape_shields_segment(raw: &str) -> String {
    raw.trim()
        .split('/')
        .map(|part| {
            let escaped = part
                .replace('-', "--")
                .replace('_', "__")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("_");
            urlencoding::encode(&escaped).into_owned()
        })
        .collect::<Vec<_>>()
        .join("%2F")
}

/// 生成符合 D4 单色约束的 Shields.io 静态徽章 URL（`dark` `#111111` / `light` `#f4f4f5`）。
pub fn build_shields_badge_url(id: &str, style: ShareBadgeStyle) -> String {
    let trimmed = id.trim();
    let message = escape_shields_segment(if trimmed.is_empty() {
        "open-source"
    } else {
        trimmed
    });
    match style {
        ShareBadgeStyle::Light => {
            format!(
                "https://img.shields.io/badge/YeZi-{message}-f4f4f5?style=flat&labelColor=111111"
            )
        }
        ShareBadgeStyle::Dark => {
            format!("https://img.shields.io/badge/YeZi-{message}-111111?style=flat&labelColor=111111&logoColor=ffffff")
        }
    }
}

/// HTML 属性值转义，防止嵌入片段注入（XSS）。
pub fn escape_html_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// 一站生成协议深链、Shields 徽章地址、Markdown 徽章与 HTML 嵌入代码。
pub fn build_share_badge_artifacts(
    id: &str,
    name: &str,
    kind: ShareBadgeKind,
    style: ShareBadgeStyle,
    link_target: ShareBadgeLinkTarget,
    landing_url_override: Option<&str>,
    fallback_landing: &str,
) -> ShareBadgeArtifacts {
    let landing_url = landing_url_override
        .map(str::trim)
        .filter(|u| {
            let lower = u.to_ascii_lowercase();
            lower.starts_with("https://") || lower.starts_with("http://")
        })
        .map(str::to_string)
        .unwrap_or_else(|| fallback_landing.trim().to_string());

    let deep_link_url = build_deep_link_url(id, kind);
    let badge_href = match link_target {
        ShareBadgeLinkTarget::DeepLink => deep_link_url.clone(),
        ShareBadgeLinkTarget::Landing => landing_url.clone(),
    };
    let shields_badge_url = build_shields_badge_url(id, style);

    let safe_name = if !name.trim().is_empty() {
        name.trim()
    } else if !id.trim().is_empty() {
        id.trim()
    } else {
        "YeZi App"
    };
    let alt_text = format!("Get {safe_name} on YeZi");
    let alt_md = alt_text.replace(['[', ']'], "");
    let markdown_snippet = format!("[![{alt_md}]({shields_badge_url})]({badge_href})");
    let html_snippet = format!(
        "<a href=\"{}\"><img src=\"{}\" alt=\"{}\" /></a>",
        escape_html_attr(&badge_href),
        escape_html_attr(&shields_badge_url),
        escape_html_attr(&alt_text),
    );

    ShareBadgeArtifacts {
        deep_link_url,
        landing_url,
        badge_href,
        shields_badge_url,
        markdown_snippet,
        html_snippet,
    }
}

/// 剥除控制字符并将竖线转义为 `\|`，避免破坏 Markdown 表格列结构。
pub fn sanitize_collection_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .map(|c| match c {
            '\r' | '\n' | '\t' | '\u{feff}' => ' ',
            _ => c,
        })
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

pub fn escape_markdown_cell(raw: &str) -> String {
    sanitize_collection_text(raw, 500).replace('|', "\\|")
}

/// 生成排版规范的 Markdown 推荐清单（含表格与 `yezi://collection` 一键打开提示）。
pub fn build_collection_markdown(
    title: &str,
    note: &str,
    apps: &[AppSummary],
    deep_link_url: &str,
    is_zh: bool,
    fallback_heading: &str,
) -> String {
    let clean_title = {
        let t = sanitize_collection_text(title, MAX_COLLECTION_TITLE_CHARS);
        if !t.is_empty() {
            t
        } else {
            let f = sanitize_collection_text(fallback_heading, MAX_COLLECTION_TITLE_CHARS);
            if !f.is_empty() {
                f
            } else if is_zh {
                "开源应用推荐清单".to_string()
            } else {
                "Recommended Open-Source Apps".to_string()
            }
        }
    };
    let clean_note = sanitize_collection_text(note, MAX_COLLECTION_NOTE_CHARS);

    let mut lines = vec![format!("# {clean_title}")];
    if !clean_note.is_empty() {
        lines.push(String::new());
        lines.push(format!("> {clean_note}"));
    }

    lines.push(String::new());
    lines.push(if is_zh {
        "| 应用 | 仓库 | 协议 | 简介 |".to_string()
    } else {
        "| App | Repository | License | Description |".to_string()
    });
    lines.push("| --- | --- | --- | --- |".to_string());

    for app in apps.iter().take(MAX_COLLECTION_APPS) {
        let raw_name = if !app.core.name.trim().is_empty() {
            app.core.name.as_str()
        } else if !app.core.repo.trim().is_empty() {
            app.core.repo.as_str()
        } else {
            app.core.id.as_str()
        };
        let app_name = escape_markdown_cell(raw_name);
        let coord = if !app.core.owner.is_empty() && !app.core.repo.is_empty() {
            format!("{}/{}", app.core.owner, app.core.repo)
        } else {
            app.core.id.clone()
        };
        let coord_cell = escape_markdown_cell(&coord);
        let repo_url = repository_url(
            app.core.forge_host.as_deref(),
            &app.core.owner,
            &app.core.repo,
        );
        let repo_cell = if repo_url.is_empty() {
            coord_cell
        } else {
            format!("[{coord_cell}]({repo_url})")
        };
        let license = {
            let l = escape_markdown_cell(&app.core.license);
            if l.is_empty() {
                "-".to_string()
            } else {
                l
            }
        };
        let raw_desc = if is_zh {
            &app.core.description
        } else {
            app.core
                .description_en
                .as_deref()
                .filter(|d| !d.trim().is_empty())
                .unwrap_or(&app.core.description)
        };
        let desc = {
            let d = escape_markdown_cell(raw_desc);
            if d.is_empty() {
                "-".to_string()
            } else {
                d
            }
        };
        lines.push(format!("| {app_name} | {repo_cell} | {license} | {desc} |"));
    }

    if !deep_link_url.is_empty() && deep_link_url.len() <= MAX_DEEPLINK_LEN {
        lines.push(String::new());
        lines.push(if is_zh {
            format!("> 在 YeZi 客户端中打开此合集预览与批量安装：`{deep_link_url}`")
        } else {
            format!("> Open in YeZi to preview and batch install: `{deep_link_url}`")
        });
    }

    lines.join("\n")
}
