//! 应用合集构建与 Markdown 清单生成（对标 `main:src/utils/collectionShare.ts`）。

use crate::i18n::Locale;
use crate::utils::app_helper::build_app_repo_url;
use yezi_core::deeplink::{
    build_collection_deeplink, BuiltCollectionDeepLink, MAX_COLLECTION_APPS, MAX_DEEPLINK_LEN,
};
use yezi_core::models::AppSummary;

pub const COLLECTION_DEFAULT_PRESELECT: usize = 15;
pub const COLLECTION_WARN_DEEPLINK_LEN: usize = 1900;

/// 构建 `yezi://collection?...` 分享链接。
pub fn encode_collection_deeplink<'a>(
    title: &str,
    note: Option<&str>,
    app_ids: impl IntoIterator<Item = &'a str>,
) -> BuiltCollectionDeepLink {
    build_collection_deeplink(title, note, app_ids)
}

/// 剥除控制字符并将竖线转义为 `\|`，避免破坏 Markdown 表格列结构。
pub fn escape_markdown_cell(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '\r' | '\n' | '\t' => ' ',
            _ => c,
        })
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect();
    cleaned.replace('|', "\\|")
}

/// 生成排版规范的 Markdown 推荐清单（含表格与 `yezi://collection` 一键打开提示）。
pub fn build_collection_markdown(
    title: &str,
    note: &str,
    apps: &[AppSummary],
    deep_link_url: &str,
    locale: Locale,
    fallback_heading: &str,
) -> String {
    let is_zh = matches!(locale, Locale::ZhCn);
    let clean_title = {
        let t = escape_markdown_cell(title, yezi_core::deeplink::MAX_COLLECTION_TITLE_CHARS);
        if !t.is_empty() {
            t
        } else {
            let f = escape_markdown_cell(
                fallback_heading,
                yezi_core::deeplink::MAX_COLLECTION_TITLE_CHARS,
            );
            if !f.is_empty() {
                f
            } else if is_zh {
                "开源应用推荐清单".to_string()
            } else {
                "Recommended Open-Source Apps".to_string()
            }
        }
    };
    let clean_note = escape_markdown_cell(note, yezi_core::deeplink::MAX_COLLECTION_NOTE_CHARS);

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
        let app_name = escape_markdown_cell(raw_name, 120);
        let coord = if !app.core.owner.is_empty() && !app.core.repo.is_empty() {
            format!("{}/{}", app.core.owner, app.core.repo)
        } else {
            app.core.id.clone()
        };
        let coord_cell = escape_markdown_cell(&coord, 160);
        let repo_url = build_app_repo_url(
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
            let l = escape_markdown_cell(&app.core.license, 40);
            if l.is_empty() {
                "-".to_string()
            } else {
                l
            }
        };
        let raw_desc = if !is_zh {
            app.core
                .description_en
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(app.core.description.as_str())
        } else {
            app.core.description.as_str()
        };
        let desc = {
            let d = escape_markdown_cell(raw_desc, 500);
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

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::models::AppCore;

    #[test]
    fn collection_markdown_escapes_pipes_and_embeds_valid_deeplink() {
        let app = AppSummary {
            core: AppCore {
                id: "acme/demo".into(),
                name: "Demo | Tool".into(),
                description_en: Some("Fast | reliable".into()),
                owner: "acme".into(),
                repo: "demo".into(),
                icon: String::new(),
                icon_bg: String::new(),
                description: "快速 | 实用".into(),
                stars: 10,
                forks: 1,
                license: "MIT".into(),
                latest_version: "v1.0.0".into(),
                category: "dev".into(),
                category_name: "开发".into(),
                is_verified: true,
                source: None,
                status: None,
                homepage: None,
                forge: None,
                forge_host: None,
                platforms: vec![],
                is_cataloged: Some(true),
                added_at: None,
                alternatives: vec![],
            },
        };
        let built = encode_collection_deeplink("Dev Stack", Some("Daily tools"), ["acme/demo"]);
        let md = build_collection_markdown(
            "Dev Stack",
            "Daily tools",
            &[app],
            &built.url,
            Locale::EnUs,
            "Fallback",
        );
        assert!(md.contains("# Dev Stack"));
        assert!(md.contains("> Daily tools"));
        assert!(md.contains("Demo \\| Tool"));
        assert!(md.contains("Fast \\| reliable"));
        assert!(md.contains(&built.url));
    }
}
