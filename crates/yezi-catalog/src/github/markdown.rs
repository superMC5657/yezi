use super::CatalogService;
use regex::Regex;
use std::sync::LazyLock;
static MD_IMG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"!\[(.*?)\]\((\s*<)?([^\s\)>]+)(>)?(\s+.*?)?\)").expect("invalid MD_IMG_RE regex")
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

        // 查询参数与片段不属于文件名，主题标记还需保留到展示阶段。
        if let Some((path, marker @ ("gh-dark-mode-only" | "gh-light-mode-only"))) =
            trimmed.split_once('#')
        {
            let cleaned = Self::clean_image_url_with_mirror(path, owner, repo);
            return format!("{cleaned}#{marker}");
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
        let (path, suffix) = trimmed.split_at(trimmed.find(['?', '#']).unwrap_or(trimmed.len()));
        let clean_path = path.trim_start_matches("./").trim_start_matches('/');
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

        format!("https://raw.githubusercontent.com/{owner}/{repo}/HEAD/{encoded_path}{suffix}")
    }

    pub fn rewrite_readme_images(raw_markdown: &str, owner: &str, repo: &str) -> String {
        super::readme_document::rewrite_images(raw_markdown, owner, repo)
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
