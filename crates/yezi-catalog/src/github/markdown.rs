use super::CatalogService;
use regex::Regex;
use std::sync::LazyLock;
static MD_IMG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"!\[(.*?)\]\((\s*<)?([^\s\)>]+)(>)?(\s+.*?)?\)").expect("invalid MD_IMG_RE regex")
});

static HTML_IMG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<img\s+([^>]*?)src=["']([^"']+)["']([^>]*?)>"#)
        .expect("invalid HTML_IMG_RE regex")
});

static LOGO_HTML_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)<img\s+[^>]*?src=["']([^"']+)["'][^>]*>"#)
        .expect("invalid LOGO_HTML_RE regex")
});

static GITHUB_BLOB_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)^https?://github\.com/([^/]+)/([^/]+)/blob/([^/]+)/([^?#]+)(?:[?#].*)?$"#)
        .expect("invalid GITHUB_BLOB_RE regex")
});

static GITHUB_RAW_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)^https?://github\.com/([^/]+)/([^/]+)/raw/([^/]+)/([^?#]+)(?:[?#].*)?$"#)
        .expect("invalid GITHUB_RAW_RE regex")
});

static MD_REF_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^(\s*\[[^\]]+\]:\s*)(\S+)(\s*.*)$"#).expect("invalid MD_REF_LINK_RE regex")
});

/// 远端地址判定（单收敛点）：仅 `http(s)` 为有效地址；`clean_image_url`
/// 拒收本地路径后返回空，调用方经此统一视为无。
pub(crate) fn is_http_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// 本地盘路径判定（单收敛点）：盘符、UNC、file/asset scheme、客户端缓存目录、
/// URL 编码形盘符一律视为本地路径。
fn is_local_disk_path(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    let b = lower.as_bytes();
    // `C:\` / `C:/`（大小写不敏感）。
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
    {
        return true;
    }
    // URL 编码形盘符（`C%3A...`）。
    if b.len() >= 4 && b[0].is_ascii_alphabetic() && b[1] == b'%' && b[2] == b'3' && b[3] == b'a' {
        return true;
    }
    // UNC（`\\server\share`）。
    if trimmed.starts_with(r"\\") {
        return true;
    }
    lower.starts_with("file:") || lower.starts_with("asset:") || lower.contains("com.yezi.app")
}

impl CatalogService {
    pub fn clean_image_url(url: &str, owner: &str, repo: &str) -> String {
        Self::clean_image_url_with_mirror(url, owner, repo)
    }

    pub fn clean_image_url_with_mirror(url: &str, owner: &str, repo: &str) -> String {
        let trimmed = url.trim().trim_matches(|c| c == '<' || c == '>');
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("mailto:")
            || trimmed.starts_with("data:")
            || trimmed.starts_with("javascript:")
        {
            return trimmed.to_string();
        }

        // 本地盘路径拒收：返回空，调用方经 `is_http_url` 统一视为无。
        if is_local_disk_path(trimmed) {
            return String::new();
        }

        // GitHub 官方素材资产与第三方 CDN 原样透传。
        if trimmed.starts_with("https://user-images.githubusercontent.com/")
            || trimmed.starts_with("http://user-images.githubusercontent.com/")
            || trimmed.starts_with("https://camo.githubusercontent.com/")
            || trimmed.starts_with("http://camo.githubusercontent.com/")
            || trimmed.starts_with("https://github.com/user-attachments/assets/")
            || trimmed.starts_with("http://github.com/user-attachments/assets/")
            || trimmed.starts_with("https://avatars.githubusercontent.com/")
            || (trimmed.contains("github.com/") && trimmed.contains("/assets/"))
        {
            return trimmed.to_string();
        }

        // GitHub Blob 页面链接转 Raw 绝对地址：
        // 支持匹配任意 owner/repo 的 blob 地址（不区分大小写，自动剥离 ?raw=true）
        if let Some(caps) = GITHUB_BLOB_RE.captures(trimmed) {
            let b_owner = &caps[1];
            let b_repo = &caps[2];
            let b_branch = &caps[3];
            let b_path = &caps[4];
            let raw_url = format!(
                "https://raw.githubusercontent.com/{}/{}/{}/{}",
                b_owner, b_repo, b_branch, b_path
            );
            return raw_url;
        }

        // GitHub Raw 页面链接转 Raw 绝对地址：
        if let Some(caps) = GITHUB_RAW_RE.captures(trimmed) {
            let r_owner = &caps[1];
            let r_repo = &caps[2];
            let r_branch = &caps[3];
            let r_path = &caps[4];
            let raw_url = format!(
                "https://raw.githubusercontent.com/{}/{}/{}/{}",
                r_owner, r_repo, r_branch, r_path
            );
            return raw_url;
        }

        // GitHub raw.githubusercontent.com 原样透传。
        if trimmed.starts_with("https://raw.githubusercontent.com/")
            || trimmed.starts_with("http://raw.githubusercontent.com/")
        {
            return trimmed.to_string();
        }

        // 其他已带 http:// 或 https:// 的外部绝对链接原样透传。
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            return trimmed.to_string();
        }

        // 相对路径转 Raw 绝对地址（如 ./assets/logo.png → HEAD 下同路径）。
        let clean_path = trimmed.trim_start_matches("./").trim_start_matches('/');
        let clean_path = clean_path.trim_start_matches("../").trim_start_matches('/');

        // 对相对路径中可能未转义的空格及特殊字符进行安全 URL 编码
        let encoded_path = clean_path
            .split('/')
            .map(|seg| {
                if seg.contains('%') {
                    seg.replace(' ', "%20")
                } else {
                    urlencoding::encode(seg).into_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("/");

        let raw_url = format!(
            "https://raw.githubusercontent.com/{}/{}/HEAD/{}",
            owner, repo, encoded_path
        );
        raw_url
    }

    pub fn rewrite_readme_images(raw_markdown: &str, owner: &str, repo: &str) -> String {
        // 1. 重写 Markdown 语法图片: ![alt](url) 或 ![alt](url "title")
        let md_replaced = MD_IMG_RE.replace_all(raw_markdown, |caps: &regex::Captures| {
            let alt = &caps[1];
            let url = &caps[3];
            let title = caps.get(5).map(|m| m.as_str()).unwrap_or("");
            // 存库只做远端改写；本地缓存替换由展示层逐图处理，不进库。
            let rewritten_url = Self::clean_image_url(url, owner, repo);
            if title.is_empty() {
                format!("![{}]({})", alt, rewritten_url)
            } else {
                format!("![{}]({}{})", alt, rewritten_url, title)
            }
        });

        // 2. 重写 Markdown 引用式链接/图片定义: [ref]: url
        let ref_replaced = MD_REF_LINK_RE.replace_all(&md_replaced, |caps: &regex::Captures| {
            let prefix_part = &caps[1];
            let url = &caps[2];
            let suffix_part = &caps[3];
            let lower_url = url.to_lowercase();
            let is_img = lower_url.ends_with(".png")
                || lower_url.ends_with(".svg")
                || lower_url.ends_with(".jpg")
                || lower_url.ends_with(".jpeg")
                || lower_url.ends_with(".gif")
                || lower_url.ends_with(".webp")
                || lower_url.ends_with(".ico")
                || lower_url.ends_with(".avif")
                || lower_url.contains("/blob/")
                || lower_url.contains("/raw/")
                || (!url.starts_with("http://")
                    && !url.starts_with("https://")
                    && !url.starts_with('#')
                    && !url.starts_with("mailto:"));
            if is_img {
                let rewritten_url = Self::clean_image_url(url, owner, repo);
                format!("{}{}{}", prefix_part, rewritten_url, suffix_part)
            } else {
                format!("{}{}{}", prefix_part, url, suffix_part)
            }
        });

        // 3. 重写 HTML <img> 标签语法: <img ... src="url" ...>
        let html_replaced = HTML_IMG_RE.replace_all(&ref_replaced, |caps: &regex::Captures| {
            let before = &caps[1];
            let url = &caps[2];
            let after = &caps[3];
            let rewritten_url = Self::clean_image_url(url, owner, repo);
            format!(r#"<img {}src="{}"{}>"#, before, rewritten_url, after)
        });

        html_replaced.into_owned()
    }

    /// 从 README 前 40 行提取首部 Logo 远端地址（仅提取 URL，不改写正文）。
    pub fn extract_logo_from_readme(raw_markdown: &str, owner: &str, repo: &str) -> Option<String> {
        let head_text = raw_markdown.lines().take(40).collect::<Vec<_>>().join("\n");

        // 1. 优先在 HTML <img> 中寻找带有 logo/icon/brand/splash 的首部图片
        for caps in LOGO_HTML_RE.captures_iter(&head_text) {
            let src = &caps[1];
            let lower = src.to_lowercase();
            if lower.contains("badge")
                || lower.contains("shields.io")
                || lower.contains("workflow")
                || lower.contains("license")
            {
                continue;
            }
            if lower.contains("logo")
                || lower.contains("icon")
                || lower.contains("app")
                || lower.contains("brand")
                || lower.contains("splash")
                || lower.ends_with(".png")
                || lower.ends_with(".svg")
            {
                let cleaned_url = Self::clean_image_url(src, owner, repo);
                // 非远端地址（本地盘路径拒收为空）直接跳过，不进 Logo 候选。
                if !is_http_url(&cleaned_url) {
                    continue;
                }
                return Some(cleaned_url);
            }
        }

        // 2. 其次在 Markdown ![alt](url) 中寻找
        for caps in MD_IMG_RE.captures_iter(&head_text) {
            let alt = caps[1].to_lowercase();
            let src = &caps[3];
            let lower_src = src.to_lowercase();
            if lower_src.contains("badge")
                || lower_src.contains("shields.io")
                || lower_src.contains("workflow")
                || lower_src.contains("license")
            {
                continue;
            }
            if alt.contains("logo")
                || alt.contains("icon")
                || alt.contains("app")
                || alt.contains("brand")
                || lower_src.contains("logo")
                || lower_src.contains("icon")
                || lower_src.ends_with(".png")
                || lower_src.ends_with(".svg")
            {
                let cleaned_url = Self::clean_image_url(src, owner, repo);
                if !is_http_url(&cleaned_url) {
                    continue;
                }
                return Some(cleaned_url);
            }
        }

        None
    }
}

#[cfg(test)]
mod logo_extraction_tests {
    use super::CatalogService;

    #[test]
    fn extracts_logo_from_centered_html_linked_html_and_markdown() {
        let centered_p = "<p align=\"center\">\n  <img src=\"assets/icon.png\" width=\"128\" height=\"128\" alt=\"jbgit logo\" />\n</p>\n# jbgit\n";
        assert_eq!(
            CatalogService::extract_logo_from_readme(centered_p, "o", "r").as_deref(),
            Some("https://raw.githubusercontent.com/o/r/HEAD/assets/icon.png")
        );

        let centered_div = "<div align=\"center\">\n  <img src=\"https://example.com/logo.png\" width=\"96\">\n  <br/>\n</div>\n# App\n";
        assert_eq!(
            CatalogService::extract_logo_from_readme(centered_div, "o", "r").as_deref(),
            Some("https://example.com/logo.png")
        );

        let linked = "<div align=\"center\"><a href=\"https://yezi-webx.pages.dev\"><img src=\"src-tauri/icons/128x128@2x.png\" width=\"112\" alt=\"YeZi\"></a></div>\n";
        assert_eq!(
            CatalogService::extract_logo_from_readme(linked, "superMC5657", "yezi").as_deref(),
            Some("https://raw.githubusercontent.com/superMC5657/yezi/HEAD/src-tauri/icons/128x128%402x.png")
        );

        let md = "![App Logo](./docs/brand.webp)\n# App\n";
        assert_eq!(
            CatalogService::extract_logo_from_readme(md, "o", "r").as_deref(),
            Some("https://raw.githubusercontent.com/o/r/HEAD/docs/brand.webp")
        );
    }

    #[test]
    fn skips_badges_and_non_logo_images() {
        let sample = concat!(
            "![License](https://img.shields.io/badge/license-MIT-blue)\n",
            "<img src=\"https://github.com/o/r/workflows/CI/badge.svg\">\n",
            "<img src=\"https://example.com/banner.jpg\" alt=\"preview\">\n",
            "![Screenshot](./docs/shot.webp)\n",
        );
        assert_eq!(
            CatalogService::extract_logo_from_readme(sample, "o", "r"),
            None
        );
    }

    #[test]
    fn rewrite_readme_images_preserves_centered_logo_container() {
        let sample = "<p align=\"center\">\n  <img src=\"assets/icon.png\" width=\"128\" height=\"128\" alt=\"jbgit logo\" />\n</p>\n# jbgit\n";
        let rewritten = CatalogService::rewrite_readme_images(sample, "o", "r");
        assert!(rewritten.contains("<p align=\"center\">"));
        assert!(rewritten
            .contains("src=\"https://raw.githubusercontent.com/o/r/HEAD/assets/icon.png\""));
        assert!(rewritten.contains("</p>"));
        assert!(rewritten.contains("# jbgit"));
    }
}
