//! 分享徽章与深链构建工具（对标 `main:src/utils/shareBadge.ts`）。

use yezi_core::config::get_project_config;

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
) -> ShareBadgeArtifacts {
    let cfg = get_project_config();
    let fallback_landing = cfg.site.web_base_url.trim().to_string();
    let landing_url = landing_url_override
        .map(str::trim)
        .filter(|u| {
            let lower = u.to_ascii_lowercase();
            lower.starts_with("https://") || lower.starts_with("http://")
        })
        .map(str::to_string)
        .unwrap_or_else(|| fallback_landing.clone());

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_badge_generates_deeplink_markdown_and_escaped_html() {
        let dark = build_share_badge_artifacts(
            "acme/my_app-cli",
            "My [App] & <Demo>",
            ShareBadgeKind::Catalog,
            ShareBadgeStyle::Dark,
            ShareBadgeLinkTarget::Landing,
            None,
        );
        assert_eq!(dark.deep_link_url, "yezi://app/acme/my_app-cli");
        assert!(dark
            .shields_badge_url
            .contains("acme%2Fmy__app--cli-111111?"));
        assert!(dark
            .markdown_snippet
            .starts_with("[![Get My App & <Demo> on YeZi]("));
        assert!(dark.markdown_snippet.contains(&dark.landing_url));
        assert!(dark
            .html_snippet
            .contains("alt=\"Get My [App] &amp; &lt;Demo&gt; on YeZi\""));

        let lp = build_share_badge_artifacts(
            "acme/new-app",
            "NewApp",
            ShareBadgeKind::Launchpad,
            ShareBadgeStyle::Light,
            ShareBadgeLinkTarget::DeepLink,
            None,
        );
        assert_eq!(lp.deep_link_url, "yezi://launchpad/acme/new-app");
        assert!(lp.shields_badge_url.contains("-f4f4f5?"));
        assert!(lp
            .markdown_snippet
            .ends_with("](yezi://launchpad/acme/new-app)"));
    }
}
