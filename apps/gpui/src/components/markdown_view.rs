//! 原生 GPUI Markdown 渲染组件（基于 `gpui_component::text::TextView`）：
//! - 严格遵守 ADR-0025：所有插图经 [`AssetImageCache`] 调用 `yezi-core` 磁盘缓存后以本地 `PathBuf` 渲染，
//!   绝不向 GPUI 图像管线传入 `http(s)://` 或 `data:` 地址；
//! - 支持 GitHub Alerts、`<picture>` 深浅色切换、HTML `<img>`/`<a>` 保真与居中媒体块渲染、
//!   多语言/仓库相对路径解析、Tree-sitter 浅/深色代码高亮与安全外链校验。

use crate::app_runtime::YeziGlobal;
use crate::components::{is_plain_link_click, selectable_text};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{is_local_image_path, is_remote_http_url, AssetImageCache};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, img, px, rems, AnyElement, App, ClickEvent, ElementId, Entity, ImageSource,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, RenderOnce, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled as _, StyledImage as _, Window,
};
use gpui_component::highlighter::HighlightTheme;
use gpui_component::text::{
    markdown_ast, MarkdownExtensions, MarkdownNode, MarkdownParseContext, TextView, TextViewStyle,
};
use gpui_component::{h_flex, v_flex};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use yezi_core::github::CatalogService;

static MD_IMG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"!\[([^\]]*)\]\((\s*<)?([^\s\)>]+)(>)?(\s+[^\)]*)?\)"#).expect("valid MD_IMG_RE")
});

static HTML_PICTURE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<picture\b[^>]*>(.*?)</picture>"#).expect("valid HTML_PICTURE_RE")
});

static HTML_SOURCE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<source\b([^>]*?)>"#).expect("valid HTML_SOURCE_RE"));

static HTML_IMG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<img\b([^>]*?)/?>"#).expect("valid HTML_IMG_RE"));

static HTML_A_OPEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<a\b([^>]*?)>"#).expect("valid HTML_A_OPEN_RE"));

static HTML_SRC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_SRC_RE")
});

static HTML_SRCSET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bsrcset\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_SRCSET_RE")
});

static HTML_MEDIA_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bmedia\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_MEDIA_RE")
});

static HTML_ALT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\balt\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_ALT_RE")
});

static HTML_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\btitle\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_TITLE_RE")
});

static HTML_WIDTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bwidth\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_WIDTH_RE")
});

static HTML_HEIGHT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bheight\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_HEIGHT_RE")
});

static HTML_STYLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bstyle\s*=\s*(?:"([^"]*)"|'([^']*)')"#).expect("valid HTML_STYLE_RE")
});

static HTML_HREF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#)
        .expect("valid HTML_HREF_RE")
});

static HTML_ALIGN_CENTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\balign\s*=\s*(?:"center"|'center'|center\b)"#)
        .expect("valid HTML_ALIGN_CENTER_RE")
});

static HTML_TEXT_ALIGN_CENTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)text-align\s*:\s*center\b"#).expect("valid HTML_TEXT_ALIGN_CENTER_RE")
});

static HTML_NON_CENTER_ALIGN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)(?:\balign\s*=\s*(?:"(left|right|justify)"|'(left|right|justify)'|(left|right|justify)\b)|text-align\s*:\s*(left|right|justify)\b)"#,
    )
    .expect("valid HTML_NON_CENTER_ALIGN_RE")
});

static HTML_COMMENT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<!--.*?-->"#).expect("valid HTML_COMMENT_RE"));

static HTML_INLINE_WRAPPER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)</?(?:strong|b|em|i|span)\b[^>]*>"#).expect("valid HTML_INLINE_WRAPPER_RE")
});

static HTML_BOLD_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<\s*(?:strong|b)\b"#).expect("valid HTML_BOLD_TAG_RE"));

static CENTERED_TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<a\b([^>]*)>\s*<img\b([^>]*?)/?>\s*</a>|<img\b([^>]*?)/?>|<a\b([^>]*)>(.*?)</a>|<em\b[^>]*>([^<]*)</em>|<(?:strong|b)\b[^>]*>([^<]*)</(?:strong|b)>|<br\s*/?>|\[!\[([^\]]*)\]\(([^\s\)]+)\)\]\(([^\s\)]+)\)|!\[([^\]]*)\]\(([^\s\)]+)\)|\[([^\]]+)\]\(([^\s\)]+)\)"#,
    )
    .expect("valid CENTERED_TOKEN_RE")
});

static COMPLEX_HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<\s*(table|thead|tbody|tr|td|th|ul|ol|li|pre|code|h[1-6]|blockquote|form|input|details|summary)\b"#)
        .expect("valid COMPLEX_HTML_TAG_RE")
});

static MD_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(\[[^\]]+\]\()(\s*<)?([^\s\)>]+)(>)?(\s+[^\)]*)?(\))"#).expect("valid MD_LINK_RE")
});

static ALERT_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?im)^>\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\][^\n]*\n((?:^>[^\n]*\n?)*)"#)
        .expect("valid ALERT_BLOCK_RE")
});

const CENTERED_MEDIA_NODE_NAME: &str = "centered-html-media";

/// 仓库上下文，用于将 Markdown 中的相对路径资源/链接归一为权威远端地址。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkdownRepoContext {
    pub owner: String,
    pub repo: String,
    pub forge_host: String,
    pub app_id: Option<String>,
}

impl MarkdownRepoContext {
    pub fn new(
        owner: impl Into<String>,
        repo: impl Into<String>,
        forge_host: impl Into<String>,
        app_id: Option<String>,
    ) -> Self {
        Self {
            owner: owner.into(),
            repo: repo.into(),
            forge_host: forge_host.into(),
            app_id,
        }
    }

    fn clean_host(&self) -> &str {
        let trimmed = self
            .forge_host
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/');
        if trimmed.is_empty() {
            "github.com"
        } else {
            trimmed
        }
    }
}

/// 图片在本地磁盘缓存中的当前状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CachedImageState {
    /// 生成稳定正文时保留经校验的图片引用，由资源表负责占位与替换。
    Reference,
    Ready(PathBuf),
    Loading,
    Failed,
}

/// 预处理后的 Markdown 渲染结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedMarkdown {
    pub markdown: String,
    pub local_images: HashMap<String, PathBuf>,
    pub urls_to_fetch: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CenteredMediaItem {
    Image {
        url: String,
        alt: String,
        width: Option<f32>,
        height: Option<f32>,
        link_url: Option<String>,
    },
    Link {
        label: String,
        url: String,
        bold: bool,
    },
    Text {
        text: String,
        bold: bool,
    },
    Placeholder(String),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CenteredMediaBlock {
    pub rows: Vec<Vec<CenteredMediaItem>>,
}

impl CenteredMediaBlock {
    fn plain_text(&self) -> String {
        self.rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|item| match item {
                        CenteredMediaItem::Text { text, .. }
                        | CenteredMediaItem::Placeholder(text) => text.as_str(),
                        CenteredMediaItem::Link { label, .. } => label.as_str(),
                        CenteredMediaItem::Image { alt, .. } => alt.trim(),
                    })
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn has_control_chars(s: &str) -> bool {
    s.chars().any(|c| (c as u32) < 0x20 || (c as u32) == 0x7f)
}

fn strip_edge_control_and_ws(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c.is_control())
}

fn escape_html_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_html_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_basic_html_entities(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn capture_attr<'a>(re: &Regex, attrs: &'a str) -> Option<&'a str> {
    re.captures(attrs)
        .and_then(|c| c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3)))
        .map(|m| m.as_str())
}

fn sanitize_img_style(raw: &str) -> Option<String> {
    let mut safe_decls = Vec::new();
    for decl in raw.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if val.is_empty() || val.to_ascii_lowercase().contains("url(") {
            continue;
        }
        if matches!(
            key.as_str(),
            "width" | "height" | "max-width" | "max-height" | "border-radius"
        ) {
            safe_decls.push(format!("{key}: {val}"));
        }
    }
    (!safe_decls.is_empty()).then(|| safe_decls.join("; "))
}

fn parse_px_dimension(raw: &str) -> Option<f32> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.ends_with('%') {
        return None;
    }
    let num = trimmed.trim_end_matches("px").trim();
    num.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

fn extract_img_dimensions(attrs: &str) -> (Option<f32>, Option<f32>) {
    let mut width = capture_attr(&HTML_WIDTH_RE, attrs).and_then(parse_px_dimension);
    let mut height = capture_attr(&HTML_HEIGHT_RE, attrs).and_then(parse_px_dimension);
    if width.is_none() || height.is_none() {
        if let Some(style) = capture_attr(&HTML_STYLE_RE, attrs) {
            for decl in style.split(';') {
                let Some((k, v)) = decl.split_once(':') else {
                    continue;
                };
                let key = k.trim().to_ascii_lowercase();
                if key == "width" && width.is_none() {
                    width = parse_px_dimension(v);
                } else if key == "height" && height.is_none() {
                    height = parse_px_dimension(v);
                }
            }
        }
    }
    (width, height)
}

fn first_srcset_url(srcset: &str) -> Option<&str> {
    srcset
        .split(',')
        .next()
        .and_then(|entry| entry.split_whitespace().next())
        .filter(|s| !s.is_empty())
}

fn extract_scheme_prefix(compact: &str) -> Option<String> {
    let colon = compact.find(':')?;
    let prefix = &compact[..colon];
    if prefix.is_empty() || prefix.contains('/') || prefix.contains('?') || prefix.contains('#') {
        return None;
    }
    let mut chars = prefix.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) {
        Some(prefix.to_ascii_lowercase())
    } else {
        None
    }
}

/// 校验并规范化外部点击链接：仅放行无凭据、无控制字符的 `http://`/`https://` 链接，
/// 或基于仓库上下文解析的相对文档地址；严厉拦截 `javascript:` / `file:` / `data:` / `vbscript:`。
pub fn validate_safe_external_url(
    raw: &str,
    repo_ctx: Option<&MarkdownRepoContext>,
) -> Option<String> {
    let trimmed = strip_edge_control_and_ws(raw).trim_matches(|c| c == '<' || c == '>');
    if trimmed.is_empty() || has_control_chars(trimmed) || trimmed.chars().any(char::is_whitespace)
    {
        return None;
    }
    // 剥除空白与控制符后再测 scheme，防 `java\tscript:` 绕过。
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    if compact.is_empty() || compact.starts_with('#') || compact.starts_with("//") {
        return None;
    }

    if let Some(scheme) = extract_scheme_prefix(&compact) {
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let lower_head = if trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        {
            format!("https://{}", &trimmed[8..])
        } else if trimmed
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        {
            format!("http://{}", &trimmed[7..])
        } else {
            return None;
        };
        let rest = lower_head
            .split_once("://")
            .map(|(_, r)| r)
            .unwrap_or_default();
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if authority.is_empty() || authority.contains('@') {
            return None;
        }
        return Some(lower_head);
    }

    // 仓库相对链接 -> https://{host}/{owner}/{repo}/blob/HEAD/{path}
    let ctx = repo_ctx?;
    let owner = ctx.owner.trim().trim_matches('/');
    let repo = ctx.repo.trim().trim_matches('/');
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    let clean_rel = trimmed
        .trim_start_matches("./")
        .trim_start_matches("../")
        .trim_start_matches('/');
    if clean_rel.is_empty() {
        return None;
    }
    let host = ctx.clean_host();
    if host.eq_ignore_ascii_case("gitlab.com") || host.contains("gitlab") {
        Some(format!(
            "https://{host}/{owner}/{repo}/-/blob/HEAD/{clean_rel}"
        ))
    } else {
        Some(format!(
            "https://{host}/{owner}/{repo}/blob/HEAD/{clean_rel}"
        ))
    }
}

/// 解析 Markdown / HTML 图片地址为规范 `http(s)://` 远端 URL（禁止 `data:` / `file:` / `javascript:` / 本地盘路径）。
pub fn resolve_markdown_image_url(
    raw: &str,
    repo_ctx: Option<&MarkdownRepoContext>,
) -> Option<String> {
    let trimmed = strip_edge_control_and_ws(raw).trim_matches(|c| c == '<' || c == '>');
    if trimmed.is_empty() || has_control_chars(trimmed) {
        return None;
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    if compact.starts_with('#') || compact.starts_with("//") {
        return None;
    }
    if let Some(scheme) = extract_scheme_prefix(&compact) {
        if scheme != "http" && scheme != "https" {
            return None;
        }
    }

    let (owner, repo, host) = match repo_ctx {
        Some(c) => (c.owner.trim(), c.repo.trim(), c.clean_host()),
        None => ("", "", "github.com"),
    };

    if is_remote_http_url(trimmed) {
        let cleaned = CatalogService::clean_image_url(trimmed, owner, repo);
        return is_remote_http_url(&cleaned).then_some(cleaned);
    }

    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    if host.eq_ignore_ascii_case("github.com") {
        let cleaned = CatalogService::clean_image_url(trimmed, owner, repo);
        return is_remote_http_url(&cleaned).then_some(cleaned);
    }
    let clean_path = trimmed
        .trim_start_matches("./")
        .trim_start_matches("../")
        .trim_start_matches('/');
    if clean_path.is_empty() {
        return None;
    }
    let lower_path = clean_path.to_ascii_lowercase();
    if lower_path.contains(':') || clean_path.starts_with(r"\\") {
        return None;
    }
    if host.contains("gitlab") {
        Some(format!(
            "https://{host}/{owner}/{repo}/-/raw/HEAD/{clean_path}"
        ))
    } else {
        Some(format!(
            "https://{host}/{owner}/{repo}/raw/HEAD/{clean_path}"
        ))
    }
}

/// 按围栏代码块（`` ``` `` / `~~~`）切分 Markdown，返回 `(是否为代码围栏段, 文本切片)`。
fn split_fenced_code_segments(source: &str) -> Vec<(bool, &str)> {
    let mut segments = Vec::new();
    let mut active_fence: Option<(u8, usize)> = None;
    let mut seg_start = 0usize;
    let mut cursor = 0usize;

    for line in source.split_inclusive('\n') {
        let trimmed_line = line.trim_end_matches(['\r', '\n']);
        let leading_spaces = trimmed_line.bytes().take_while(|&b| b == b' ').count();
        let rest = &trimmed_line[leading_spaces..];
        let fence_marker = if leading_spaces <= 3 {
            let first = rest.as_bytes().first().copied();
            if matches!(first, Some(b'`' | b'~')) {
                let ch = first.unwrap();
                let count = rest.bytes().take_while(|&b| b == ch).count();
                (count >= 3).then_some((ch, count, &rest[count..]))
            } else {
                None
            }
        } else {
            None
        };

        if let Some((open_ch, open_len)) = active_fence {
            cursor += line.len();
            if let Some((ch, count, trailing)) = fence_marker {
                if ch == open_ch && count >= open_len && trailing.trim().is_empty() {
                    segments.push((true, &source[seg_start..cursor]));
                    seg_start = cursor;
                    active_fence = None;
                }
            }
        } else if let Some((ch, count, trailing)) = fence_marker {
            // CommonMark 规定反引号围栏 info string 中不能再含反引号
            if ch == b'`' && trailing.contains('`') {
                cursor += line.len();
                continue;
            }
            if cursor > seg_start {
                segments.push((false, &source[seg_start..cursor]));
            }
            seg_start = cursor;
            cursor += line.len();
            active_fence = Some((ch, count));
        } else {
            cursor += line.len();
        }
    }

    if seg_start < source.len() {
        segments.push((active_fence.is_some(), &source[seg_start..]));
    }
    segments
}

/// 将 `<picture>` 块按当前深/浅色主题折叠为对应的单个 `<img>` 标签。
fn resolve_html_pictures(input: &str, is_dark: bool) -> String {
    if !input.to_ascii_lowercase().contains("<picture") {
        return input.to_string();
    }
    let desired_scheme = if is_dark { "dark" } else { "light" };
    HTML_PICTURE_RE
        .replace_all(input, |caps: &regex::Captures| {
            let inner = &caps[1];
            let mut matched_src: Option<String> = None;
            for src_caps in HTML_SOURCE_RE.captures_iter(inner) {
                let attrs = &src_caps[1];
                let media = capture_attr(&HTML_MEDIA_RE, attrs)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if media.contains("prefers-color-scheme") && media.contains(desired_scheme) {
                    if let Some(srcset) = capture_attr(&HTML_SRCSET_RE, attrs) {
                        if let Some(url) = first_srcset_url(srcset) {
                            matched_src = Some(unescape_basic_html_entities(url));
                            break;
                        }
                    }
                }
            }

            if let Some(img_caps) = HTML_IMG_RE.captures(inner) {
                let img_attrs = &img_caps[1];
                if let Some(src) = matched_src {
                    let escaped = escape_html_attr(&src);
                    if HTML_SRC_RE.is_match(img_attrs) {
                        let replaced_attrs = HTML_SRC_RE
                            .replace(img_attrs, format!(r#"src="{escaped}""#))
                            .into_owned();
                        format!("<img{replaced_attrs}>")
                    } else {
                        format!(r#"<img src="{escaped}"{img_attrs}>"#)
                    }
                } else {
                    img_caps[0].to_string()
                }
            } else if let Some(src) = matched_src {
                format!(r#"<img src="{}" />"#, escape_html_attr(&src))
            } else {
                String::new()
            }
        })
        .into_owned()
}

/// 提取 Markdown（含内嵌 HTML `<img>` 与 `<picture><source srcset>`）中全部去重后的远端图片 URL。
pub fn extract_markdown_image_urls(
    markdown: &str,
    repo_ctx: Option<&MarkdownRepoContext>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for (is_code, segment) in split_fenced_code_segments(markdown) {
        if is_code {
            continue;
        }
        for caps in MD_IMG_RE.captures_iter(segment) {
            if let Some(resolved) = resolve_markdown_image_url(&caps[3], repo_ctx) {
                if seen.insert(resolved.clone()) {
                    out.push(resolved);
                }
            }
        }
        for caps in HTML_IMG_RE.captures_iter(segment) {
            let attrs = &caps[1];
            if let Some(src) = capture_attr(&HTML_SRC_RE, attrs) {
                let unescaped = unescape_basic_html_entities(src);
                if let Some(resolved) = resolve_markdown_image_url(&unescaped, repo_ctx) {
                    if seen.insert(resolved.clone()) {
                        out.push(resolved);
                    }
                }
            }
        }
        for pic_caps in HTML_PICTURE_RE.captures_iter(segment) {
            let inner = &pic_caps[1];
            for src_caps in HTML_SOURCE_RE.captures_iter(inner) {
                if let Some(srcset) = capture_attr(&HTML_SRCSET_RE, &src_caps[1]) {
                    if let Some(url) = first_srcset_url(srcset) {
                        let unescaped = unescape_basic_html_entities(url);
                        if let Some(resolved) = resolve_markdown_image_url(&unescaped, repo_ctx) {
                            if seen.insert(resolved.clone()) {
                                out.push(resolved);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// 预处理 GitHub Alerts（`> [!NOTE]` 等）为兼容标准 Markdown 块引用的格式。
pub fn preprocess_github_alerts(markdown: &str, locale: Locale) -> String {
    if !markdown.contains("[!") {
        return markdown.to_string();
    }
    ALERT_BLOCK_RE
        .replace_all(markdown, |caps: &regex::Captures| {
            let kind = caps[1].to_ascii_lowercase();
            let title_key = match kind.as_str() {
                "note" => "detail.readme.alert_note",
                "tip" => "detail.readme.alert_tip",
                "important" => "detail.readme.alert_important",
                "warning" => "detail.readme.alert_warning",
                "caution" => "detail.readme.alert_caution",
                _ => "detail.readme.alert_note",
            };
            let title = t(locale, title_key);
            let mut body_lines = Vec::new();
            for line in caps[2].lines() {
                let stripped = line.strip_prefix('>').unwrap_or(line);
                let stripped = stripped.strip_prefix(' ').unwrap_or(stripped);
                body_lines.push(format!("> {stripped}"));
            }
            format!("> **{title}**\n>\n{}\n\n", body_lines.join("\n"))
        })
        .into_owned()
}

/// 图片改写器：把图片引用改写为缓存本地映射或加载/失败占位，并累计待拉取远端图片。
struct ImageRewriter<'a, F: FnMut(&str) -> CachedImageState> {
    repo_ctx: Option<&'a MarkdownRepoContext>,
    locale: Locale,
    lookup: F,
    local_images: HashMap<String, PathBuf>,
    urls_to_fetch: Vec<String>,
    seen_fetch: HashSet<String>,
}

enum ResolvedImageAction {
    Ready(String),
    Loading,
    Failed,
    Invalid,
}

impl<F: FnMut(&str) -> CachedImageState> ImageRewriter<'_, F> {
    fn resolve_image(&mut self, raw_url: &str) -> ResolvedImageAction {
        let Some(resolved_url) = resolve_markdown_image_url(raw_url, self.repo_ctx) else {
            return ResolvedImageAction::Invalid;
        };

        match (self.lookup)(&resolved_url) {
            CachedImageState::Reference => ResolvedImageAction::Ready(resolved_url),
            CachedImageState::Ready(path) if is_local_image_path(&path) => {
                self.local_images.insert(resolved_url.clone(), path);
                ResolvedImageAction::Ready(resolved_url)
            }
            CachedImageState::Ready(_) | CachedImageState::Loading => {
                if self.seen_fetch.insert(resolved_url.clone()) {
                    self.urls_to_fetch.push(resolved_url);
                }
                ResolvedImageAction::Loading
            }
            CachedImageState::Failed => ResolvedImageAction::Failed,
        }
    }

    fn loading_placeholder_text(&self, clean_alt: &str) -> String {
        let loading = t(self.locale, "app.loading");
        if clean_alt.is_empty() {
            loading.to_string()
        } else {
            format!("{clean_alt} · {loading}")
        }
    }

    fn failed_placeholder_text(&self, clean_alt: &str) -> (bool, String) {
        if clean_alt.is_empty() {
            let msg = t_args(
                self.locale,
                "detail.readme.image_load_failed",
                &[("name", "image")],
            );
            (true, format!("[{msg}]"))
        } else {
            (false, format!("[{clean_alt}]"))
        }
    }

    /// 改写 Markdown 图片 `![alt](url)`。
    fn replace_markdown_img(&mut self, alt: &str, raw_url: &str) -> String {
        let clean_alt = alt.trim();
        match self.resolve_image(raw_url) {
            ResolvedImageAction::Invalid => {
                if clean_alt.is_empty() {
                    String::new()
                } else {
                    format!("[{clean_alt}]")
                }
            }
            ResolvedImageAction::Ready(resolved_url) => format!("![{clean_alt}]({resolved_url})"),
            ResolvedImageAction::Loading => {
                format!("*{}*", self.loading_placeholder_text(clean_alt))
            }
            ResolvedImageAction::Failed => {
                let (emph, text) = self.failed_placeholder_text(clean_alt);
                if emph {
                    format!("*{text}*")
                } else {
                    text
                }
            }
        }
    }

    /// 改写 HTML `<img ...>` 标签：保留为标准 HTML `<img>`（供 `html5ever` 在 `<p>`/`<a>` 内原生解析并保留 `width`/`height`）。
    fn replace_html_img(&mut self, attrs: &str) -> String {
        let raw_src = capture_attr(&HTML_SRC_RE, attrs)
            .map(unescape_basic_html_entities)
            .unwrap_or_default();
        let clean_alt = capture_attr(&HTML_ALT_RE, attrs)
            .map(unescape_basic_html_entities)
            .unwrap_or_default();
        let clean_alt = clean_alt.trim();

        match self.resolve_image(&raw_src) {
            ResolvedImageAction::Invalid => {
                if clean_alt.is_empty() {
                    String::new()
                } else {
                    format!("[{}]", escape_html_text(clean_alt))
                }
            }
            ResolvedImageAction::Ready(resolved_url) => {
                let mut out = format!(r#"<img src="{}""#, escape_html_attr(&resolved_url));
                if !clean_alt.is_empty() {
                    out.push_str(&format!(r#" alt="{}""#, escape_html_attr(clean_alt)));
                }
                if let Some(title) = capture_attr(&HTML_TITLE_RE, attrs) {
                    let t_clean = unescape_basic_html_entities(title);
                    if !t_clean.trim().is_empty() {
                        out.push_str(&format!(r#" title="{}""#, escape_html_attr(t_clean.trim())));
                    }
                }
                if let Some(w) = capture_attr(&HTML_WIDTH_RE, attrs) {
                    if !w.trim().is_empty() {
                        out.push_str(&format!(r#" width="{}""#, escape_html_attr(w.trim())));
                    }
                }
                if let Some(h) = capture_attr(&HTML_HEIGHT_RE, attrs) {
                    if !h.trim().is_empty() {
                        out.push_str(&format!(r#" height="{}""#, escape_html_attr(h.trim())));
                    }
                }
                if let Some(style) =
                    capture_attr(&HTML_STYLE_RE, attrs).and_then(sanitize_img_style)
                {
                    out.push_str(&format!(r#" style="{}""#, escape_html_attr(&style)));
                }
                out.push_str(" />");
                out
            }
            ResolvedImageAction::Loading => {
                let label = escape_html_text(&self.loading_placeholder_text(clean_alt));
                format!("<em>{label}</em>")
            }
            ResolvedImageAction::Failed => {
                let (emph, text) = self.failed_placeholder_text(clean_alt);
                let escaped = escape_html_text(&text);
                if emph {
                    format!("<em>{escaped}</em>")
                } else {
                    escaped
                }
            }
        }
    }
}

fn sanitize_html_links(input: &str, repo_ctx: Option<&MarkdownRepoContext>) -> String {
    if !input.to_ascii_lowercase().contains("<a") {
        return input.to_string();
    }
    HTML_A_OPEN_RE
        .replace_all(input, |caps: &regex::Captures| {
            let attrs = &caps[1];
            let Some(raw_href) = capture_attr(&HTML_HREF_RE, attrs) else {
                return caps[0].to_string();
            };
            let unescaped = unescape_basic_html_entities(raw_href);
            if unescaped.trim().starts_with('#') {
                return caps[0].to_string();
            }
            let replaced = if let Some(safe) = validate_safe_external_url(&unescaped, repo_ctx) {
                HTML_HREF_RE
                    .replace(attrs, format!(r#"href="{}""#, escape_html_attr(&safe)))
                    .into_owned()
            } else {
                HTML_HREF_RE.replace(attrs, "").into_owned()
            };
            format!("<a{replaced}>")
        })
        .into_owned()
}

/// 预处理 Markdown（带主题模式）：跳过围栏代码块、展开 GitHub Alerts、折叠 `<picture>`、
/// 保真改写 HTML `<img>` 与 Markdown 图片、清洗危险 HTML/Markdown 链接。
pub fn preprocess_markdown_for_render_with_theme(
    raw_markdown: &str,
    repo_ctx: Option<&MarkdownRepoContext>,
    locale: Locale,
    is_dark: bool,
    lookup: impl FnMut(&str) -> CachedImageState,
) -> PreparedMarkdown {
    crate::frame_trace::count("scan.readme");
    let mut images = ImageRewriter {
        repo_ctx,
        locale,
        lookup,
        local_images: HashMap::new(),
        urls_to_fetch: Vec::new(),
        seen_fetch: HashSet::new(),
    };

    let mut output = String::with_capacity(raw_markdown.len());

    for (is_code, segment) in split_fenced_code_segments(raw_markdown) {
        if is_code {
            output.push_str(segment);
            continue;
        }

        let with_alerts = preprocess_github_alerts(segment, locale);
        let with_pictures = resolve_html_pictures(&with_alerts, is_dark);

        // 1. 改写 HTML <img> 标签（保留为 HTML <img>，不转成 Markdown 语法）。
        let html_rewritten = HTML_IMG_RE.replace_all(&with_pictures, |caps: &regex::Captures| {
            images.replace_html_img(&caps[1])
        });

        // 2. 改写 Markdown 图片语法 ![alt](url)。
        let md_img_rewritten = MD_IMG_RE.replace_all(&html_rewritten, |caps: &regex::Captures| {
            let alt = &caps[1];
            let raw_url = &caps[3];
            images.replace_markdown_img(alt, raw_url)
        });

        // 3. 清洗 HTML <a href="..."> 链接协议并补全仓库相对链接。
        let sanitized_html_links = sanitize_html_links(&md_img_rewritten, repo_ctx);

        // 4. 拦截危险 Markdown 链接协议（保留已解析本地图片的 ![alt](url) 不受影响）。
        let sanitized_links =
            MD_LINK_RE.replace_all(&sanitized_html_links, |caps: &regex::Captures| {
                let full_start = caps.get(0).map(|m| m.start()).unwrap_or(0);
                if full_start > 0 && sanitized_html_links.as_bytes()[full_start - 1] == b'!' {
                    return caps[0].to_string();
                }
                let prefix = &caps[1];
                let raw_url = &caps[3];
                let title = caps.get(5).map(|m| m.as_str()).unwrap_or("");
                let suffix = &caps[6];
                if raw_url.trim().starts_with('#') {
                    return caps[0].to_string();
                }
                if let Some(safe) = validate_safe_external_url(raw_url, repo_ctx) {
                    format!("{prefix}{safe}{title}{suffix}")
                } else {
                    let label = prefix
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix("]("))
                        .unwrap_or(prefix);
                    label.to_string()
                }
            });

        output.push_str(&sanitized_links);
    }

    PreparedMarkdown {
        markdown: output,
        local_images: images.local_images,
        urls_to_fetch: images.urls_to_fetch,
    }
}

fn is_centered_tag(tag: &str, attrs: &str) -> bool {
    if tag.eq_ignore_ascii_case("center") {
        return true;
    }
    if HTML_ALIGN_CENTER_RE.is_match(attrs) {
        return true;
    }
    capture_attr(&HTML_STYLE_RE, attrs).is_some_and(|s| HTML_TEXT_ALIGN_CENTER_RE.is_match(s))
}

fn is_wrapper_tag_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("p")
        || name.eq_ignore_ascii_case("div")
        || name.eq_ignore_ascii_case("center")
}

/// 解析起始位置处的 `<p|div|center ...>` 开始标签，返回 `(tag_name, attrs, consumed_bytes)`。
fn parse_opening_wrapper_tag(s: &str) -> Option<(&str, &str, usize)> {
    let bytes = s.as_bytes();
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let mut name_end = 1usize;
    while name_end < bytes.len() && bytes[name_end].is_ascii_alphabetic() {
        name_end += 1;
    }
    let tag = &s[1..name_end];
    if !is_wrapper_tag_name(tag) {
        return None;
    }
    if let Some(&next) = bytes.get(name_end) {
        if !next.is_ascii_whitespace() && next != b'>' && next != b'/' {
            return None;
        }
    }
    let mut i = name_end;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            let attrs = &s[name_end..i];
            if attrs.trim_end().ends_with('/') {
                return None;
            }
            return Some((tag, attrs, i + 1));
        }
        i += 1;
    }
    None
}

/// 解析起始位置处的 `</tag>` 闭合标签，返回消耗的字节长度。
fn parse_closing_tag(s: &str, expected_tag: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'<' || bytes[1] != b'/' {
        return None;
    }
    let mut name_end = 2usize;
    while name_end < bytes.len() && bytes[name_end].is_ascii_alphabetic() {
        name_end += 1;
    }
    if !s[2..name_end].eq_ignore_ascii_case(expected_tag) {
        return None;
    }
    let mut i = name_end;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) == Some(&b'>') {
        Some(i + 1)
    } else {
        None
    }
}

/// 在 `s`（位于开始标签 `>` 之后）中查找与 `tag` 配对的闭合标签，返回 `(body_end, close_end)`。
fn find_matching_wrapper_close(s: &str, tag: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut depth = 1usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if let Some(close_len) = parse_closing_tag(&s[i..], tag) {
            depth -= 1;
            if depth == 0 {
                return Some((i, i + close_len));
            }
            i += close_len;
            continue;
        }
        if let Some((nested_tag, _, open_len)) = parse_opening_wrapper_tag(&s[i..]) {
            if nested_tag.eq_ignore_ascii_case(tag) {
                depth += 1;
            }
            i += open_len;
            continue;
        }
        i += 1;
    }
    None
}

/// 将居中容器内可能嵌套的 `<p>`/`<div>`/`<center>` 按行片段展平；若子容器显式声明非居中对齐则放弃。
fn collect_centered_row_fragments<'a>(inner: &'a str, out: &mut Vec<&'a str>) -> Option<()> {
    let bytes = inner.as_bytes();
    let mut cursor = 0usize;
    let mut scan = 0usize;

    while scan < bytes.len() {
        if bytes[scan] != b'<' {
            scan += 1;
            continue;
        }
        if let Some((tag, attrs, open_len)) = parse_opening_wrapper_tag(&inner[scan..]) {
            if HTML_NON_CENTER_ALIGN_RE.is_match(attrs) {
                return None;
            }
            let prefix = inner[cursor..scan].trim();
            if !prefix.is_empty() {
                out.push(prefix);
            }
            let after_open = scan + open_len;
            let (body_len, close_end) = find_matching_wrapper_close(&inner[after_open..], tag)?;
            collect_centered_row_fragments(&inner[after_open..after_open + body_len], out)?;
            scan = after_open + close_end;
            cursor = scan;
            continue;
        }
        scan += 1;
    }

    let tail = inner[cursor..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    Some(())
}

fn build_html_centered_image(
    img_attrs: &str,
    link_url: Option<String>,
) -> Option<CenteredMediaItem> {
    let url = capture_attr(&HTML_SRC_RE, img_attrs)
        .map(unescape_basic_html_entities)
        .unwrap_or_default();
    if url.is_empty() {
        return None;
    }
    let alt = capture_attr(&HTML_ALT_RE, img_attrs)
        .map(unescape_basic_html_entities)
        .unwrap_or_default();
    let (width, height) = extract_img_dimensions(img_attrs);
    Some(CenteredMediaItem::Image {
        url,
        alt,
        width,
        height,
        link_url,
    })
}

fn collapse_inline_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = false;
    for ch in s.trim().chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn parse_inline_gap_text(gap: &str, current_row: &mut Vec<CenteredMediaItem>) -> Option<()> {
    let stripped = HTML_INLINE_WRAPPER_RE.replace_all(gap, "");
    if stripped.contains('<') || stripped.contains('>') {
        return None;
    }
    let text = collapse_inline_whitespace(&unescape_basic_html_entities(&stripped));
    if !text.is_empty() {
        current_row.push(CenteredMediaItem::Text { text, bold: false });
    }
    Some(())
}

fn parse_centered_fragment_rows(frag: &str, rows: &mut Vec<Vec<CenteredMediaItem>>) -> Option<()> {
    let mut current_row: Vec<CenteredMediaItem> = Vec::new();
    let mut cursor = 0usize;

    let flush_row = |current_row: &mut Vec<CenteredMediaItem>,
                     rows: &mut Vec<Vec<CenteredMediaItem>>|
     -> Option<()> {
        if current_row.is_empty() {
            return Some(());
        }
        let has_image = current_row
            .iter()
            .any(|item| matches!(item, CenteredMediaItem::Image { .. }));
        if !has_image {
            let text_len: usize = current_row
                .iter()
                .map(|item| match item {
                    CenteredMediaItem::Link { label, .. } => label.chars().count(),
                    CenteredMediaItem::Text { text, .. } => text.chars().count(),
                    CenteredMediaItem::Placeholder(t) => t.chars().count(),
                    CenteredMediaItem::Image { .. } => 0,
                })
                .sum();
            if text_len > 240 {
                return None;
            }
        }
        rows.push(std::mem::take(current_row));
        Some(())
    };

    for tok in CENTERED_TOKEN_RE.captures_iter(frag) {
        let m = tok.get(0)?;
        parse_inline_gap_text(&frag[cursor..m.start()], &mut current_row)?;
        cursor = m.end();

        let matched = m.as_str();
        if matched.to_ascii_lowercase().starts_with("<br") {
            flush_row(&mut current_row, rows)?;
            continue;
        }

        if let (Some(a_attrs), Some(img_attrs)) = (tok.get(1), tok.get(2)) {
            let link_url = capture_attr(&HTML_HREF_RE, a_attrs.as_str())
                .map(unescape_basic_html_entities)
                .filter(|u| !u.trim().is_empty());
            if let Some(item) = build_html_centered_image(img_attrs.as_str(), link_url) {
                current_row.push(item);
            }
        } else if let Some(img_attrs) = tok.get(3) {
            if let Some(item) = build_html_centered_image(img_attrs.as_str(), None) {
                current_row.push(item);
            }
        } else if let (Some(a_attrs), Some(a_body)) = (tok.get(4), tok.get(5)) {
            let bold = HTML_BOLD_TAG_RE.is_match(a_body.as_str());
            let stripped = HTML_INLINE_WRAPPER_RE.replace_all(a_body.as_str(), "");
            if stripped.contains('<') || stripped.contains('>') {
                return None;
            }
            let label = collapse_inline_whitespace(&unescape_basic_html_entities(&stripped));
            if label.is_empty() {
                continue;
            }
            let href = capture_attr(&HTML_HREF_RE, a_attrs.as_str())
                .map(unescape_basic_html_entities)
                .map(|u| u.trim().to_string())
                .filter(|u| !u.is_empty());
            if let Some(url) = href {
                current_row.push(CenteredMediaItem::Link { label, url, bold });
            } else {
                current_row.push(CenteredMediaItem::Text { text: label, bold });
            }
        } else if let Some(em_body) = tok.get(6) {
            let text = collapse_inline_whitespace(&unescape_basic_html_entities(em_body.as_str()));
            if !text.is_empty() {
                current_row.push(CenteredMediaItem::Placeholder(text));
            }
        } else if let Some(strong_body) = tok.get(7) {
            let text =
                collapse_inline_whitespace(&unescape_basic_html_entities(strong_body.as_str()));
            if !text.is_empty() {
                current_row.push(CenteredMediaItem::Text { text, bold: true });
            }
        } else if let (Some(alt), Some(img_url), Some(href)) = (tok.get(8), tok.get(9), tok.get(10))
        {
            current_row.push(CenteredMediaItem::Image {
                url: img_url.as_str().to_string(),
                alt: alt.as_str().to_string(),
                width: None,
                height: None,
                link_url: Some(href.as_str().to_string()),
            });
        } else if let (Some(alt), Some(img_url)) = (tok.get(11), tok.get(12)) {
            current_row.push(CenteredMediaItem::Image {
                url: img_url.as_str().to_string(),
                alt: alt.as_str().to_string(),
                width: None,
                height: None,
                link_url: None,
            });
        } else if let (Some(label), Some(href)) = (tok.get(13), tok.get(14)) {
            let clean_label = collapse_inline_whitespace(label.as_str());
            if !clean_label.is_empty() {
                current_row.push(CenteredMediaItem::Link {
                    label: clean_label,
                    url: href.as_str().to_string(),
                    bold: false,
                });
            }
        }
    }

    parse_inline_gap_text(&frag[cursor..], &mut current_row)?;
    flush_row(&mut current_row, rows)?;
    Some(())
}

/// 解析 `<p align="center">` / `<div align="center">` / `<center>`（含嵌套 `<p>`/`<div>`）中的居中媒体与导航链接块。
pub(crate) fn parse_centered_media_block(html: &str) -> Option<CenteredMediaBlock> {
    let no_comments = HTML_COMMENT_RE.replace_all(html, "");
    let trimmed = no_comments.trim();
    if trimmed.is_empty() || COMPLEX_HTML_TAG_RE.is_match(trimmed) {
        return None;
    }

    let mut rows: Vec<Vec<CenteredMediaItem>> = Vec::new();
    let mut cursor = 0usize;

    while cursor < trimmed.len() {
        let rest = &trimmed[cursor..];
        let leading_ws = rest.len() - rest.trim_start().len();
        cursor += leading_ws;
        if cursor >= trimmed.len() {
            break;
        }

        let (tag, attrs, open_len) = parse_opening_wrapper_tag(&trimmed[cursor..])?;
        if !is_centered_tag(tag, attrs) {
            return None;
        }
        let after_open = cursor + open_len;
        let (body_len, close_end) = find_matching_wrapper_close(&trimmed[after_open..], tag)?;
        let inner = &trimmed[after_open..after_open + body_len];
        cursor = after_open + close_end;

        let mut fragments = Vec::new();
        collect_centered_row_fragments(inner, &mut fragments)?;
        for frag in fragments {
            parse_centered_fragment_rows(frag, &mut rows)?;
        }
    }

    if rows.is_empty() {
        return None;
    }

    Some(CenteredMediaBlock { rows })
}

#[derive(Clone)]
struct CenteredMediaRenderContext {
    readme_layout: bool,
    local_images: Arc<HashMap<String, Arc<gpui::RenderImage>>>,
    repo_ctx: Option<MarkdownRepoContext>,
    on_open_url: Option<OpenExternalUrlFn>,
}

fn open_centered_link(
    safe: &str,
    opener: &Option<OpenExternalUrlFn>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(custom) = opener {
        custom(safe, window, cx);
    } else {
        open_safe_url_via_core(safe, cx);
    }
}

fn render_centered_media_block(
    node: &MarkdownNode,
    render_ctx: &CenteredMediaRenderContext,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(block) = node.data::<CenteredMediaBlock>() else {
        return div().into_any_element();
    };
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let text_primary = palette.text_primary;
    let text_secondary = palette.text_secondary;
    let text_tertiary = palette.text_tertiary;
    let brand_primary = palette.brand_primary;
    let text_xs = theme.typography.xs;
    let text_sm = theme.typography.sm;
    // 限制的是居中行的各个 flex 子项，而非裁掉溢出行；长链接仍可换行并维持点击目标。
    let item_box = || {
        div().when(render_ctx.readme_layout, |el| {
            el.min_w_0().max_w_full().whitespace_normal()
        })
    };
    let readme = render_ctx.readme_layout;
    let item_text = |id: (&'static str, usize), value: &str, clickable: bool| {
        if readme {
            selectable_text(id, value)
                .when(clickable, |el| el.cursor_pointer())
                .into_any_element()
        } else {
            value.to_owned().into_any_element()
        }
    };
    let row_elements: Vec<AnyElement> = block
        .rows
        .iter()
        .enumerate()
        .map(|(row_ix, items)| {
            let children: Vec<AnyElement> = items
                .iter()
                .enumerate()
                .map(|(item_ix, item)| match item {
                    CenteredMediaItem::Image {
                        url,
                        alt,
                        width,
                        height,
                        link_url,
                    } => {
                        // ADR-0025：仅从预处理映射或注入的 AssetImageCache 读取已落盘的本地 PathBuf，绝不透传远端 URL。
                        let media_el: AnyElement =
                            if let Some(source) = render_ctx.local_images.get(url) {
                                let mut image_el = img(source.clone())
                                    .id(("md-centered-img", item_ix))
                                    .object_fit(ObjectFit::Contain)
                                    .max_w_full()
                                    .rounded(YeziTheme::global(cx).radii.xs);
                                if let Some(w) = *width {
                                    image_el = image_el.w(px(w));
                                }
                                if let Some(h) = *height {
                                    image_el = image_el.h(px(h));
                                }
                                image_el.into_any_element()
                            } else {
                                let fallback = if alt.trim().is_empty() {
                                    String::new()
                                } else {
                                    format!("[{}]", alt.trim())
                                };
                                item_box()
                                    .text_size(text_xs)
                                    .text_color(text_tertiary)
                                    .when(!fallback.is_empty(), |el| {
                                        el.child(item_text(
                                            ("md-centered-alt", item_ix),
                                            &fallback,
                                            false,
                                        ))
                                    })
                                    .into_any_element()
                            };

                        let safe_href = link_url.as_deref().and_then(|href| {
                            validate_safe_external_url(href, render_ctx.repo_ctx.as_ref())
                        });
                        if let Some(safe) = safe_href {
                            let opener = render_ctx.on_open_url.clone();
                            item_box()
                                .id(("md-centered-link", item_ix))
                                .cursor_pointer()
                                .on_click(move |ev, window, cx| {
                                    if !readme || is_plain_link_click(ev) {
                                        open_centered_link(&safe, &opener, window, cx);
                                    }
                                })
                                .child(media_el)
                                .into_any_element()
                        } else {
                            media_el
                        }
                    }
                    CenteredMediaItem::Link { label, url, bold } => {
                        let safe_href =
                            validate_safe_external_url(url, render_ctx.repo_ctx.as_ref());
                        let is_anchor = url.trim().starts_with('#');
                        let clickable = safe_href.is_some();
                        let mut el = item_box()
                            .id(("md-centered-text-link", item_ix))
                            .debug_selector(|| format!("md-centered-text-link-{row_ix}-{item_ix}"))
                            .text_size(text_sm)
                            .text_color(if clickable || is_anchor {
                                brand_primary
                            } else {
                                text_secondary
                            });
                        if *bold {
                            el = el.font_weight(FONT_WEIGHT_SEMIBOLD);
                        }
                        if let Some(safe) = safe_href {
                            let opener = render_ctx.on_open_url.clone();
                            el = el.cursor_pointer().hover(|s| s.underline()).on_click(
                                move |ev, window, cx| {
                                    if !readme || is_plain_link_click(ev) {
                                        open_centered_link(&safe, &opener, window, cx);
                                    }
                                },
                            );
                        }
                        el.child(item_text(
                            ("md-centered-text-link-text", item_ix),
                            label,
                            clickable,
                        ))
                        .into_any_element()
                    }
                    CenteredMediaItem::Text { text, bold } => {
                        let is_sep = matches!(text.as_str(), "·" | "|" | "•" | "/" | "-" | "—");
                        let mut el = item_box()
                            .debug_selector(|| format!("md-centered-text-{row_ix}-{item_ix}"))
                            .text_size(text_sm)
                            .text_color(if *bold {
                                text_primary
                            } else if is_sep {
                                text_tertiary
                            } else {
                                text_secondary
                            });
                        if *bold {
                            el = el.font_weight(FONT_WEIGHT_SEMIBOLD);
                        }
                        el.child(item_text(("md-centered-text", item_ix), text, false))
                            .into_any_element()
                    }
                    CenteredMediaItem::Placeholder(text) => item_box()
                        .text_size(text_xs)
                        .text_color(text_tertiary)
                        .italic()
                        .child(item_text(("md-centered-placeholder", item_ix), text, false))
                        .into_any_element(),
                })
                .collect();

            h_flex()
                .id(("md-centered-row", row_ix))
                .w_full()
                .justify_center()
                .items_center()
                .flex_wrap()
                .gap(px(6.0))
                .children(children)
                .into_any_element()
        })
        .collect();

    v_flex()
        .id((
            "md-centered-block",
            node.source_range().map_or(0, |range| range.start),
        ))
        .w_full()
        .items_center()
        .gap(px(10.0))
        .py(px(4.0))
        .children(row_elements)
        .into_any_element()
}

/// 进程级稳定的解析器扩展基座：`parser_revision` 恒定，渲染时挂载视图级 `block_renderer` 不会触发 `TextViewState` 重复解析。
static CENTERED_MEDIA_EXTENSIONS: LazyLock<MarkdownExtensions> =
    LazyLock::new(|| centered_media_extensions(false));
static README_MEDIA_EXTENSIONS: LazyLock<MarkdownExtensions> =
    LazyLock::new(|| centered_media_extensions(true));

fn centered_media_extensions(readme: bool) -> MarkdownExtensions {
    MarkdownExtensions::default().block_parser(
        move |node: &markdown_ast::Node, _cx: &MarkdownParseContext<'_>| {
            let markdown_ast::Node::Html(html) = node else {
                return None;
            };
            let parsed = parse_centered_media_block(&html.value)?;
            // 跨段选区由外层 Markdown 导出，单独选中的子视图不参与这次复制。
            let text = readme.then(|| parsed.plain_text());
            let node =
                MarkdownNode::new(CENTERED_MEDIA_NODE_NAME, parsed).markdown(html.value.clone());
            Some(if let Some(text) = text {
                node.text(text)
            } else {
                node
            })
        },
    )
}

pub type OpenExternalUrlFn = Arc<dyn Fn(&str, &mut Window, &mut App) + Send + Sync>;

/// 每份不可变正文拥有一个缓存槽。替换文档即更换修订，视图关闭即释放。
#[derive(Clone, Default)]
pub struct MarkdownDocument {
    source: SharedString,
    prepared: std::rc::Rc<std::cell::RefCell<Option<PreparedDocument>>>,
}

#[derive(Clone)]
struct PreparedDocument {
    repo: Option<MarkdownRepoContext>,
    locale: Locale,
    dark: bool,
    text: SharedString,
    urls: std::rc::Rc<Vec<String>>,
}

impl From<String> for MarkdownDocument {
    fn from(source: String) -> Self {
        Self {
            source: source.into(),
            ..Default::default()
        }
    }
}

impl MarkdownDocument {
    pub fn matches(&self, raw: &str) -> bool {
        self.source.as_ref() == raw
    }
    pub fn is_empty(&self) -> bool {
        self.source.trim().is_empty()
    }

    fn prepare(
        &self,
        repo: Option<&MarkdownRepoContext>,
        locale: Locale,
        dark: bool,
    ) -> PreparedDocument {
        let mut slot = self.prepared.borrow_mut();
        if let Some(doc) = slot.as_ref() {
            if doc.repo.as_ref() == repo && doc.locale == locale && doc.dark == dark {
                return doc.clone();
            }
        }
        crate::frame_trace::count("28.markdown.prepare");
        let mut urls = Vec::new();
        let mut seen = HashSet::new();
        let prepared =
            preprocess_markdown_for_render_with_theme(&self.source, repo, locale, dark, |url| {
                if seen.insert(url.to_owned()) {
                    urls.push(url.to_owned());
                }
                CachedImageState::Reference
            });
        let doc = PreparedDocument {
            repo: repo.cloned(),
            locale,
            dark,
            text: prepared.markdown.into(),
            urls: std::rc::Rc::new(urls),
        };
        *slot = Some(doc.clone());
        doc
    }
}

/// 原生 Markdown 富文本视图：封装 `gpui_component::text::TextView`、`AssetImageCache` 零直连图片代理与安全外链点击。
#[derive(IntoElement)]
pub struct MarkdownView {
    id: ElementId,
    source: MarkdownDocument,
    repo_ctx: Option<MarkdownRepoContext>,
    asset_cache: Option<Entity<AssetImageCache>>,
    scrollable: bool,
    compact: bool,
    readme_layout: bool,
    on_open_url: Option<OpenExternalUrlFn>,
}

impl MarkdownView {
    pub fn new(id: impl Into<ElementId>, source: impl Into<MarkdownDocument>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            repo_ctx: None,
            asset_cache: None,
            scrollable: false,
            compact: false,
            readme_layout: false,
            on_open_url: None,
        }
    }

    pub fn repo_context(mut self, ctx: MarkdownRepoContext) -> Self {
        self.repo_ctx = Some(ctx);
        self
    }

    pub fn asset_cache(mut self, cache: Entity<AssetImageCache>) -> Self {
        self.asset_cache = Some(cache);
        self
    }

    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    /// 紧凑讨论模式（12px 正文 + 1.6 行高，匹配 `DiscussionMarkdown`）。
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// 详情页 README：由外层弹窗纵向滚动，仅宽表格按需横滚。
    pub(crate) fn readme_layout(mut self) -> Self {
        self.readme_layout = true;
        self
    }

    pub fn on_open_url(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.on_open_url = Some(Arc::new(handler));
        self
    }
}

fn open_safe_url_via_core(url: &str, cx: &App) {
    let url_owned = url.to_string();
    if let Some(global) = YeziGlobal::try_global(cx) {
        let core = Arc::clone(&global.core);
        global.tokio.spawn(async move {
            if let Err(err) = core.system().open_url(&url_owned) {
                log::warn!(target: "app", "open external url blocked/failed: {err}");
            }
        });
    } else {
        std::thread::spawn(move || {
            let _ = yezi_core::services::system::open_external_url(&url_owned);
        });
    }
}

impl RenderOnce for MarkdownView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (
            is_dark,
            code_bg,
            code_border,
            inline_bg,
            brand_primary,
            text_secondary,
            body_font_size,
            sm_font_size,
            h1_size,
            h2_size,
            h3_size,
            base_size,
            code_radius,
        ) = {
            let theme = YeziTheme::global(cx);
            let palette = &theme.palette;
            (
                theme.is_dark(),
                palette.bg_hover,
                palette.border_subtle,
                palette.bg_hover,
                palette.brand_primary,
                palette.text_secondary,
                if self.compact {
                    theme.typography.sm
                } else {
                    theme.typography.base
                },
                theme.typography.sm,
                theme.typography.xl,
                theme.typography.lg,
                theme.typography.md,
                theme.typography.base,
                theme.radii.sm,
            )
        };
        let locale = Locale::current(cx);

        let cache_ref = self
            .asset_cache
            .clone()
            .or_else(|| AssetImageCache::try_global(cx));
        let prepared = self.source.prepare(self.repo_ctx.as_ref(), locale, is_dark);
        let mut local_images = HashMap::new();
        if let Some(cache) = cache_ref {
            let app_id = self.repo_ctx.as_ref().and_then(|c| c.app_id.clone());
            let mut pending = Vec::new();
            for url in prepared.urls.iter() {
                let guard = cache.read(cx);
                guard.track(url, window);
                if let Some(path) = guard.peek_cached(url) {
                    if let Some(image) = crate::stores::local_image::asset_image(
                        &path,
                        Some(&cache),
                        Some(url),
                        app_id.as_deref(),
                        window,
                        cx,
                    ) {
                        crate::frame_trace::count("image.resolved");
                        local_images.insert(url.clone(), image);
                    }
                } else if guard.should_request_cached(url) {
                    pending.push(url.clone());
                }
            }
            if !pending.is_empty() && YeziGlobal::try_global(cx).is_some() {
                cache.update(cx, |c, cx| {
                    for url in pending {
                        c.ensure_cached(&url, app_id.as_deref(), cx);
                    }
                });
            }
        }
        let local_images = Arc::new(local_images);
        let ctx_for_links = self.repo_ctx.clone();
        let custom_opener = self.on_open_url.clone();
        let centered_render_ctx = CenteredMediaRenderContext {
            readme_layout: self.readme_layout,
            local_images: Arc::clone(&local_images),
            repo_ctx: self.repo_ctx.clone(),
            on_open_url: self.on_open_url.clone(),
        };
        let parser = if self.readme_layout {
            &*README_MEDIA_EXTENSIONS
        } else {
            &*CENTERED_MEDIA_EXTENSIONS
        };
        let extensions =
            parser
                .clone()
                .block_renderer(CENTERED_MEDIA_NODE_NAME, move |node, window, cx| {
                    render_centered_media_block(node, &centered_render_ctx, window, cx)
                });

        let mut style = TextViewStyle {
            paragraph_gap: rems(0.5),
            heading_base_font_size: base_size,
            heading_font_size: Some(Arc::new(move |level, _| match level {
                1 => h1_size,
                2 => h2_size,
                3 => h3_size,
                _ => base_size,
            })),
            is_dark,
            highlight_theme: if is_dark {
                HighlightTheme::default_dark()
            } else {
                HighlightTheme::default_light()
            },
            code_block: StyleRefinement::default()
                .bg(code_bg)
                .border_1()
                .border_color(code_border)
                .rounded(code_radius)
                .px(px(12.0))
                .py(px(8.0))
                .text_size(sm_font_size),
            inline_code: gpui::HighlightStyle {
                background_color: Some(inline_bg),
                ..Default::default()
            },
            ..Default::default()
        };

        if self.readme_layout {
            style.table.overflow.x = Some(gpui::Overflow::Scroll);
            // 只给围栏操作留出一行；代码由 TextView 软换行，复制内容不含视觉折行。
            style.code_block = style.code_block.pt(px(40.));
        }

        let blockquote_style = StyleRefinement::default()
            .border_l_3()
            .border_color(brand_primary)
            .pl(px(12.0))
            .text_color(text_secondary);

        let line_h = if self.compact {
            gpui::relative(1.6)
        } else {
            gpui::relative(1.65)
        };

        div()
            .w_full()
            .text_size(body_font_size)
            .line_height(line_h)
            .child(
                TextView::markdown(self.id, prepared.text)
                    .style(style)
                    .when(self.readme_layout, |view| {
                        view.code_block_actions(move |block, _, _| {
                            h_flex()
                                .gap(px(6.))
                                .text_size(sm_font_size)
                                .text_color(text_secondary)
                                .when_some(block.lang(), |row, lang| {
                                    row.child(div().max_w(px(120.)).truncate().child(lang))
                                })
                                .child(
                                    div()
                                        .debug_selector(|| "detail-readme-code-copy".into())
                                        .child(
                                            gpui_component::clipboard::Clipboard::new(
                                                "readme-code-copy",
                                            )
                                            .value(block.code()),
                                        ),
                                )
                        })
                    })
                    .blockquote_style(blockquote_style)
                    .markdown_extensions(extensions)
                    .selectable(true)
                    .scrollable(self.scrollable)
                    .image_source(move |uri| {
                        // ADR-0025 绝对兜底：只允许返还已验证本地文件 PathBuf，绝不透传任何远端 URL。
                        if let Some(source) = local_images.get(uri.as_ref()) {
                            return ImageSource::Render(source.clone());
                        }
                        ImageSource::Custom(Arc::new(|_, _| None))
                    })
                    .on_link_click(move |href: &SharedString, _: &ClickEvent, window, cx| {
                        if let Some(safe) =
                            validate_safe_external_url(href.as_ref(), ctx_for_links.as_ref())
                        {
                            if let Some(opener) = &custom_opener {
                                opener(&safe, window, cx);
                            } else {
                                open_safe_url_via_core(&safe, cx);
                            }
                        }
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn document_reuses_preparation_and_releases_its_only_slot() {
        let doc = MarkdownDocument::from("![asset](a.png)\n\n> [!NOTE]\n> text".to_owned());
        let repo = MarkdownRepoContext::new("owner", "one", "github.com", None);
        let first = doc.prepare(Some(&repo), Locale::EnUs, false);
        for _ in 0..10 {
            assert!(std::rc::Rc::ptr_eq(
                &first.urls,
                &doc.prepare(Some(&repo), Locale::EnUs, false).urls
            ));
        }
        assert_eq!(first.urls.len(), 1);
        let next = MarkdownRepoContext::new("owner", "two", "github.com", None);
        assert_ne!(
            first.urls,
            doc.prepare(Some(&next), Locale::EnUs, false).urls
        );
        let weak = std::rc::Rc::downgrade(&doc.prepared);
        drop(doc);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn extract_and_resolve_markdown_and_html_images() {
        let ctx = MarkdownRepoContext::new("Acme", "Demo", "github.com", Some("acme/demo".into()));
        let md = concat!(
            "# Title\n",
            "![Logo](./assets/logo.png)\n",
            "<p align=\"center\"><img src=\"https://github.com/Acme/Demo/blob/main/docs/shot.webp?raw=true\" width=\"200\"></p>\n",
            "![Evil](javascript:alert(1))\n",
            "![Local](C:\\secret\\a.png)\n",
        );

        let extracted = extract_markdown_image_urls(md, Some(&ctx));
        assert_eq!(
            extracted,
            vec![
                "https://raw.githubusercontent.com/Acme/Demo/HEAD/assets/logo.png".to_string(),
                "https://raw.githubusercontent.com/Acme/Demo/main/docs/shot.webp".to_string(),
            ]
        );
    }

    #[test]
    fn preprocess_replaces_cached_images_with_local_paths_and_handles_loading_and_failures() {
        let dir = tempfile::tempdir().unwrap();
        let cached_file = dir.path().join("logo.png");
        fs::write(&cached_file, b"png").unwrap();

        let ctx = MarkdownRepoContext::new("acme", "demo", "github.com", None);
        let md = concat!(
            "![Cached](./logo.png)\n",
            "![Pending](https://example.com/pending.png)\n",
            "![Broken](https://example.com/broken.png)\n",
        );

        let prepared =
            preprocess_markdown_for_render_with_theme(md, Some(&ctx), Locale::EnUs, true, |url| {
                if url.ends_with("/logo.png") {
                    CachedImageState::Ready(cached_file.clone())
                } else if url.ends_with("/broken.png") {
                    CachedImageState::Failed
                } else {
                    CachedImageState::Loading
                }
            });

        let cached_url = "https://raw.githubusercontent.com/acme/demo/HEAD/logo.png";
        assert_eq!(prepared.local_images.get(cached_url), Some(&cached_file));
        assert!(prepared
            .markdown
            .contains(&format!("![Cached]({cached_url})")));
        assert_eq!(
            prepared.urls_to_fetch,
            vec!["https://example.com/pending.png".to_string()]
        );
        // 绝无任何未缓存远端图片 URL 残留在将交给 TextView 的 Markdown 中
        assert!(!prepared
            .markdown
            .contains("https://example.com/pending.png"));
        assert!(!prepared.markdown.contains("https://example.com/broken.png"));
        assert!(prepared.markdown.contains("[Broken]"));
    }

    #[test]
    fn html_images_inside_centered_links_stay_html_and_preserve_attributes() {
        let dir = tempfile::tempdir().unwrap();
        let logo_svg = dir.path().join("logo-auto.svg");
        let discord_svg = dir.path().join("discord.svg");
        let npm_svg = dir.path().join("npm.svg");
        fs::write(&logo_svg, b"<svg/>").unwrap();
        fs::write(&discord_svg, b"<svg/>").unwrap();
        fs::write(&npm_svg, b"<svg/>").unwrap();

        let ctx = MarkdownRepoContext::new("earendil-works", "pi", "github.com", None);
        let raw = concat!(
            "<p align=\"center\">\n",
            "  <a href=\"https://pi.dev\"><img src=\"https://pi.dev/logo-auto.svg\" alt=\"pi logo\" width=\"128\" /></a>\n",
            "</p>\n\n",
            "<p align=\"center\">\n",
            "  <a href=\"https://discord.gg/pi\"><img src=\"https://img.shields.io/badge/discord-community-5865F2?style=flat-square&amp;logo=discord&amp;logoColor=white\" alt=\"Discord\" /></a>\n",
            "  <a href=\"./CONTRIBUTING.md\"><img src=\"https://img.shields.io/npm/v/@earendil-works/pi-coding-agent?style=flat-square\" alt=\"npm\" /></a>\n",
            "  <a href=\"javascript:alert(1)\">XSS</a>\n",
            "</p>\n",
        );

        // 未命中时绝不泄露远端图片地址，且使用 HTML <em> 占位
        let miss =
            preprocess_markdown_for_render_with_theme(raw, Some(&ctx), Locale::EnUs, true, |_| {
                CachedImageState::Loading
            });
        assert!(!miss.markdown.contains("logo-auto.svg"));
        assert!(!miss.markdown.contains("img.shields.io"));
        assert!(!miss.markdown.contains("javascript:"));
        assert!(miss.markdown.contains("<em>pi logo ·"));

        // 命中后保留 HTML <img> 与 width 属性，绝不转写成破坏 HTML 块的 `![pi logo](...)`
        let hit =
            preprocess_markdown_for_render_with_theme(raw, Some(&ctx), Locale::EnUs, true, |url| {
                if url.contains("logo-auto.svg") {
                    CachedImageState::Ready(logo_svg.clone())
                } else if url.contains("discord-community") {
                    CachedImageState::Ready(discord_svg.clone())
                } else {
                    CachedImageState::Ready(npm_svg.clone())
                }
            });
        assert!(
            !hit.markdown.contains("![pi logo]"),
            "HTML <img> inside <p>/<a> must not be rewritten into raw Markdown image syntax"
        );
        assert!(hit
            .markdown
            .contains(r#"<img src="https://pi.dev/logo-auto.svg" alt="pi logo" width="128" />"#));
        assert!(hit
            .markdown
            .contains("https://github.com/earendil-works/pi/blob/HEAD/CONTRIBUTING.md"));
        assert!(!hit.markdown.contains("javascript:"));

        let first_block = hit.markdown.split("\n\n").next().unwrap();
        let parsed_logo = parse_centered_media_block(first_block).expect("centered logo block");
        assert_eq!(parsed_logo.rows.len(), 1);
        assert_eq!(
            parsed_logo.rows[0],
            vec![CenteredMediaItem::Image {
                url: "https://pi.dev/logo-auto.svg".to_string(),
                alt: "pi logo".to_string(),
                width: Some(128.0),
                height: None,
                link_url: Some("https://pi.dev".to_string()),
            }]
        );
    }

    #[test]
    fn picture_selects_dark_or_light_source_and_fenced_code_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let dark_png = dir.path().join("dark.png");
        let light_png = dir.path().join("light.png");
        fs::write(&dark_png, b"png").unwrap();
        fs::write(&light_png, b"png").unwrap();

        let md = concat!(
            "<picture>\n",
            "  <source media=\"(prefers-color-scheme: dark)\" srcset=\"https://example.com/dark.png\">\n",
            "  <source media=\"(prefers-color-scheme: light)\" srcset=\"https://example.com/light.png\">\n",
            "  <img src=\"https://example.com/light.png\" alt=\"Brand\" width=\"160\">\n",
            "</picture>\n\n",
            "```markdown\n",
            "![Sample](https://example.com/not-fetched.png)\n",
            "<img src=\"https://example.com/also-not-fetched.png\" />\n",
            "```\n",
        );

        let extracted = extract_markdown_image_urls(md, None);
        assert!(extracted.contains(&"https://example.com/dark.png".to_string()));
        assert!(extracted.contains(&"https://example.com/light.png".to_string()));
        assert!(!extracted.contains(&"https://example.com/not-fetched.png".to_string()));

        let dark_out =
            preprocess_markdown_for_render_with_theme(md, None, Locale::EnUs, true, |u| {
                if u.ends_with("dark.png") {
                    CachedImageState::Ready(dark_png.clone())
                } else {
                    CachedImageState::Ready(light_png.clone())
                }
            });
        assert!(dark_out
            .markdown
            .contains(r#"<img src="https://example.com/dark.png" alt="Brand" width="160" />"#));
        // 围栏代码块内容必须原样保留
        assert!(dark_out
            .markdown
            .contains("![Sample](https://example.com/not-fetched.png)"));
        assert!(dark_out
            .markdown
            .contains("<img src=\"https://example.com/also-not-fetched.png\" />"));

        let light_out =
            preprocess_markdown_for_render_with_theme(md, None, Locale::EnUs, false, |u| {
                if u.ends_with("dark.png") {
                    CachedImageState::Ready(dark_png.clone())
                } else {
                    CachedImageState::Ready(light_png.clone())
                }
            });
        assert!(light_out
            .markdown
            .contains(r#"<img src="https://example.com/light.png" alt="Brand" width="160" />"#));
    }

    #[test]
    fn dangerous_link_schemes_are_blocked_and_relative_links_resolved() {
        let ctx = MarkdownRepoContext::new("acme", "demo", "github.com", None);
        for bad in [
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "java\tscript:alert(1)",
            "file:///C:/Windows/win.ini",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:msgbox(1)",
            "https://user:pass@example.com",
            "//evil.example/path",
            "yezi://install/acme/demo",
        ] {
            assert!(
                validate_safe_external_url(bad, Some(&ctx)).is_none(),
                "{bad:?} must be blocked"
            );
        }

        assert_eq!(
            validate_safe_external_url("HTTPS://example.com/docs", Some(&ctx)).as_deref(),
            Some("https://example.com/docs")
        );
        assert_eq!(
            validate_safe_external_url("./docs/GUIDE.md", Some(&ctx)).as_deref(),
            Some("https://github.com/acme/demo/blob/HEAD/docs/GUIDE.md")
        );

        let sanitized = preprocess_markdown_for_render_with_theme(
            "Click [XSS](javascript:alert(1)) or [Docs](./README.md)",
            Some(&ctx),
            Locale::EnUs,
            true,
            |_| CachedImageState::Loading,
        );
        assert!(!sanitized.markdown.contains("javascript:"));
        assert!(sanitized.markdown.contains("XSS"));
        assert!(sanitized
            .markdown
            .contains("https://github.com/acme/demo/blob/HEAD/README.md"));
    }

    #[test]
    fn dynamic_badges_resolve_through_asset_cache_without_direct_remote_urls() {
        let dir = tempfile::tempdir().unwrap();
        let shields_svg = dir.path().join("shields.svg");
        let workflow_svg = dir.path().join("workflow.svg");
        let camo_png = dir.path().join("camo.png");
        fs::write(&shields_svg, b"<svg/>").unwrap();
        fs::write(&workflow_svg, b"<svg/>").unwrap();
        fs::write(&camo_png, b"png").unwrap();

        let shields_url = "https://img.shields.io/badge/YeZi-demo-111111?style=flat";
        let workflow_url = "https://github.com/acme/demo/actions/workflows/ci.yml/badge.svg";
        let camo_url = "https://camo.githubusercontent.com/abc123";
        let md = format!(
            "![Shields]({shields_url})\n![CI]({workflow_url})\n<img src=\"{camo_url}\" alt=\"Camo\" />"
        );

        let mut cache = AssetImageCache::new();
        let lookup = |cache: &AssetImageCache, url: &str| {
            if let Some(path) = cache.peek_cached(url) {
                CachedImageState::Ready(path)
            } else if cache.is_failed_backoff(url) {
                CachedImageState::Failed
            } else {
                CachedImageState::Loading
            }
        };

        // 1. 首次未命中：全部进入 urls_to_fetch，绝不透传远端 URL 到 TextView Markdown
        let miss = preprocess_markdown_for_render_with_theme(&md, None, Locale::EnUs, true, |u| {
            lookup(&cache, u)
        });
        assert_eq!(
            miss.urls_to_fetch,
            vec![camo_url, shields_url, workflow_url]
        );
        assert!(miss.local_images.is_empty());
        assert!(!miss.markdown.contains("img.shields.io"));
        assert!(!miss.markdown.contains("camo.githubusercontent.com"));
        assert!(!miss.markdown.contains("actions/workflows"));

        // 2. 经代理落盘后命中本地 PathBuf
        assert!(cache.insert_cached(shields_url, shields_svg.clone()));
        assert!(cache.insert_cached(workflow_url, workflow_svg.clone()));
        assert!(cache.insert_cached(camo_url, camo_png.clone()));
        let hit = preprocess_markdown_for_render_with_theme(&md, None, Locale::EnUs, true, |u| {
            lookup(&cache, u)
        });
        assert!(hit.urls_to_fetch.is_empty());
        assert_eq!(hit.local_images.get(shields_url), Some(&shields_svg));
        assert_eq!(hit.local_images.get(workflow_url), Some(&workflow_svg));
        assert_eq!(hit.local_images.get(camo_url), Some(&camo_png));

        // 3. 动态徽章 TTL 过期或临时文件缺失后自动重新入队拉取
        assert!(cache.insert_cached_with_expiry(
            shields_url,
            shields_svg,
            Some(std::time::Instant::now() - std::time::Duration::from_secs(1)),
        ));
        fs::remove_file(&camo_png).unwrap();
        assert_eq!(cache.peek_cached(camo_url), Some(camo_png));
        let refreshed =
            preprocess_markdown_for_render_with_theme(&md, None, Locale::EnUs, true, |u| {
                lookup(&cache, u)
            });
        assert_eq!(refreshed.urls_to_fetch, vec![shields_url]);
        assert_eq!(
            refreshed.local_images.get(workflow_url),
            Some(&workflow_svg)
        );
    }

    #[test]
    fn nested_centered_div_with_link_rows_and_badges_parses_cleanly() {
        let html = concat!(
            "<div align=\"center\">\n",
            "  <p><img src=\"https://example.com/herdr.png\" alt=\"herdr\" width=\"128\" /></p>\n",
            "  <p>\n",
            "    <a href=\"https://herdr.dev\">herdr.dev</a> ·\n",
            "    <a href=\"#install\">安装</a> ·\n",
            "    <a href=\"./docs/quickstart.md\">快速开始</a>\n",
            "  </p>\n",
            "  <p><a href=\"./README.md\">English</a> · <strong>简体中文</strong></p>\n",
            "  <p>\n",
            "    <a href=\"https://github.com/herdrdev/herdr\"><img src=\"https://img.shields.io/badge/stars-55k-111\" alt=\"Stars\" /></a>\n",
            "    [![release](https://img.shields.io/badge/release-v0.9.5-222)](./CHANGELOG.md)\n",
            "  </p>\n",
            "</div>",
        );

        let block = parse_centered_media_block(html).expect("nested centered div must parse");
        assert_eq!(block.rows.len(), 4);
        assert_eq!(
            block.rows[0],
            vec![CenteredMediaItem::Image {
                url: "https://example.com/herdr.png".to_string(),
                alt: "herdr".to_string(),
                width: Some(128.0),
                height: None,
                link_url: None,
            }]
        );
        assert_eq!(
            block.rows[1],
            vec![
                CenteredMediaItem::Link {
                    label: "herdr.dev".to_string(),
                    url: "https://herdr.dev".to_string(),
                    bold: false,
                },
                CenteredMediaItem::Text {
                    text: "·".to_string(),
                    bold: false,
                },
                CenteredMediaItem::Link {
                    label: "安装".to_string(),
                    url: "#install".to_string(),
                    bold: false,
                },
                CenteredMediaItem::Text {
                    text: "·".to_string(),
                    bold: false,
                },
                CenteredMediaItem::Link {
                    label: "快速开始".to_string(),
                    url: "./docs/quickstart.md".to_string(),
                    bold: false,
                },
            ]
        );
        assert_eq!(
            block.rows[2],
            vec![
                CenteredMediaItem::Link {
                    label: "English".to_string(),
                    url: "./README.md".to_string(),
                    bold: false,
                },
                CenteredMediaItem::Text {
                    text: "·".to_string(),
                    bold: false,
                },
                CenteredMediaItem::Text {
                    text: "简体中文".to_string(),
                    bold: true,
                },
            ]
        );
        assert_eq!(block.rows[3].len(), 2);

        // 显式非居中子块必须回退默认 HTML 渲染器
        let non_centered = "<div align=\"center\"><p align=\"left\">left aligned</p></div>";
        assert!(parse_centered_media_block(non_centered).is_none());
    }
}
