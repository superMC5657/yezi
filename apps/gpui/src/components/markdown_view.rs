//! 原生 GPUI Markdown 渲染组件（基于 `gpui_base::TextView`）：
//! - 严格遵守 ADR-0025：所有插图经 [`AssetImageCache`] 调用 `yezi-core` 磁盘缓存后以本地 `PathBuf` 渲染，
//!   绝不向 GPUI 图像管线传入 `http(s)://` 或 `data:` 地址；
//! - 支持 GitHub Alerts、`<picture>` 深浅色切换、HTML `<img>`/`<a>` 保真、折叠段落与无表头表格、
//!   多语言/仓库相对路径解析、Syntect 浅/深色代码高亮与安全外链校验。

use super::markdown_html::{self, HtmlIsland, ImageRow, RowAlign};
use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{copy_icon, CopyMark, RevealOnFocus as _};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{is_local_image_path, is_remote_http_url, AssetImageCache};
use crate::theme::{YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    div, px, rems, AnyElement, App, AppContext as _, ClickEvent, ElementId, Entity, Hsla,
    ImageSource, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled as _, Window,
};
use gpui_base::text::{
    markdown_ast, CaretAffinity, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    TextViewState,
};
use gpui_base::{TextView, TextViewStyle};
use gpui_component::{h_flex, v_flex, ActiveTheme as _, Icon};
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

static MD_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(\[[^\]]+\]\()(\s*<)?([^\s\)>]+)(>)?(\s+[^\)]*)?(\))"#).expect("valid MD_LINK_RE")
});

static ALERT_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?im)^>\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\][^\n]*\n((?:^>[^\n]*\n?)*)"#)
        .expect("valid ALERT_BLOCK_RE")
});

const HTML_ISLAND_NODE_NAME: &str = "html-island";

/// 仓库上下文，用于将 Markdown 中的相对路径资源/链接归一为权威远端地址。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkdownRepoContext {
    pub owner: String,
    pub repo: String,
    pub forge_host: String,
    pub app_id: Option<String>,
    pub(crate) readme: bool,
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
            readme: false,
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

pub(super) use yezi_core::services::split_fenced_code_segments;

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
                out.push_str(r#" align="middle" />"#);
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
                    .replace(
                        attrs,
                        regex::NoExpand(&format!(r#"href="{}""#, escape_html_attr(&safe))),
                    )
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

    let readme = repo_ctx.filter(|ctx| ctx.readme);
    let resolved = if let Some(ctx) = readme {
        std::borrow::Cow::Owned(yezi_core::services::prepare_markdown(
            raw_markdown,
            &ctx.owner,
            &ctx.repo,
            &ctx.forge_host,
            is_dark,
        ))
    } else {
        yezi_core::services::resolve_references(raw_markdown)
    };
    let mut output = String::with_capacity(resolved.len());

    for (is_code, segment) in yezi_core::services::split_code_segments(&resolved) {
        if is_code {
            output.push_str(segment);
            continue;
        }

        let mut with_pictures = preprocess_github_alerts(segment, locale);
        if readme.is_none() {
            with_pictures = yezi_core::services::resolve_html_pictures(&with_pictures, is_dark);
        }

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

        output.push_str(&markdown_html::normalize_inline(&sanitized_links));
    }

    PreparedMarkdown {
        markdown: markdown_html::normalize_blocks(&output),
        local_images: images.local_images,
        urls_to_fetch: images.urls_to_fetch,
    }
}

mod navigation;
pub(crate) use navigation::ReadmeNavigation;
use navigation::{index_readme, scroll_to_line, InternalLink, ReadmeIndex};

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
    index: std::rc::Rc<ReadmeIndex>,
    state: Option<ReadmeNavigation>,
    generation: std::rc::Rc<()>,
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
        render: Option<(&Window, &App)>,
    ) -> PreparedDocument {
        let mut slot = self.prepared.borrow_mut();
        if let Some(doc) = slot.as_ref() {
            if doc.repo.as_ref() == repo && doc.locale == locale && doc.dark == dark {
                return doc.clone();
            }
        }
        let mut doc = PreparedDocument {
            repo: repo.cloned(),
            locale,
            dark,
            text: "…".into(),
            urls: Default::default(),
            index: Default::default(),
            state: None,
            generation: Default::default(),
        };
        // Keep small comments immediate. Large documents share a single pending
        // slot, invalidated by a theme, locale or repository change.
        if let Some((window, cx)) = render.filter(|_| self.source.len() > 16 * 1024) {
            // 同一 README 切换主题时继续显示上一帧，避免滚动范围归零和图片订阅丢失。
            if let Some(last) = slot.as_ref().filter(|d| {
                repo.is_some_and(|r| r.readme) && d.repo.as_ref() == repo && d.locale == locale
            }) {
                doc.text = last.text.clone();
                doc.urls = last.urls.clone();
                doc.index = last.index.clone();
                doc.state = last.state.clone();
            }
            let source = self.source.clone();
            let repo = repo.cloned();
            let task = cx
                .background_executor()
                .spawn(async move { Self::normalize(&source, repo.as_ref(), locale, dark) });
            let weak = std::rc::Rc::downgrade(&self.prepared);
            let pending = doc.generation.clone();
            let view = window.current_view();
            cx.spawn(async move |cx: &mut gpui::AsyncApp| {
                let (text, urls, index) = task.await;
                let Some(slot) = weak.upgrade() else { return };
                let mut current = slot.borrow_mut();
                if let Some(active) = current
                    .as_mut()
                    .filter(|d| std::rc::Rc::ptr_eq(&pending, &d.generation))
                {
                    active.text = text.into();
                    active.index = index.into();
                    active.urls = std::rc::Rc::new(urls);
                    let update = active.state.as_mut().map(|nav| {
                        nav.index = active.index.clone();
                        nav.pending.set(None);
                        (nav.state.clone(), active.text.clone())
                    });
                    drop(current);
                    cx.update(|cx| {
                        if let Some((state, text)) = update {
                            state.update(cx, |state, cx| state.set_text(&text, cx));
                        }
                        cx.notify(view);
                    });
                }
            })
            .detach();
        } else {
            let (text, urls, index) = Self::normalize(&self.source, repo, locale, dark);
            doc.text = text.into();
            doc.index = index.into();
            doc.urls = std::rc::Rc::new(urls);
        }
        *slot = Some(doc.clone());
        doc
    }

    pub(crate) fn navigation(
        &self,
        repo: &MarkdownRepoContext,
        window: &Window,
        cx: &mut App,
    ) -> ReadmeNavigation {
        let doc = self.prepare(
            Some(repo),
            Locale::current(cx),
            YeziTheme::global(cx).is_dark(),
            Some((window, cx)),
        );
        doc.state.unwrap_or_else(|| {
            let nav = ReadmeNavigation {
                state: cx.new(|cx| TextViewState::markdown(&doc.text, cx).hit_testable(true)),
                index: doc.index,
                pending: Default::default(),
            };
            self.prepared.borrow_mut().as_mut().unwrap().state = Some(nav.clone());
            nav
        })
    }

    fn normalize(
        source: &str,
        repo: Option<&MarkdownRepoContext>,
        locale: Locale,
        dark: bool,
    ) -> (String, Vec<String>, ReadmeIndex) {
        crate::frame_trace::count("28.markdown.prepare");
        let mut urls = Vec::new();
        let mut seen = HashSet::new();
        let prepared =
            preprocess_markdown_for_render_with_theme(source, repo, locale, dark, |url| {
                if seen.insert(url.to_owned()) {
                    urls.push(url.to_owned());
                }
                CachedImageState::Reference
            });
        let (text, index) = if repo.is_some_and(|r| r.readme) {
            index_readme(prepared.markdown)
        } else {
            (prepared.markdown, ReadmeIndex::default())
        };
        (text, urls, index)
    }
}

/// 原生 Markdown 富文本视图：封装 `gpui_base::TextView`、`AssetImageCache` 零直连图片代理与安全外链点击。
#[derive(IntoElement)]
pub struct MarkdownView {
    id: ElementId,
    source: MarkdownDocument,
    repo_ctx: Option<MarkdownRepoContext>,
    asset_cache: Option<Entity<AssetImageCache>>,
    scrollable: bool,
    compact: bool,
    readme_layout: bool,
    navigation: Option<(ReadmeNavigation, gpui::ScrollHandle)>,
    on_open_url: Option<OpenExternalUrlFn>,
    internal_link: Option<InternalLink>,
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
            navigation: None,
            internal_link: None,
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

    pub(crate) fn navigate(
        mut self,
        nav: ReadmeNavigation,
        scroll: gpui::ScrollHandle,
        handler: impl Fn(&str, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.navigation = Some((nav, scroll));
        self.internal_link = Some(Arc::new(handler));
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

/// 进程级稳定的解析器扩展基座：`parser_revision` 恒定，渲染时挂载视图级 `block_renderer` 不会触发重复解析。
static HTML_ISLAND_PARSER: LazyLock<MarkdownExtensions> = LazyLock::new(|| {
    MarkdownExtensions::default().block_parser(
        |node: &markdown_ast::Node, _cx: &MarkdownParseContext<'_>| {
            let markdown_ast::Node::Html(html) = node else {
                return None;
            };
            let island = HtmlIsland::parse(&html.value)?;
            // 跨段选区由外层 Markdown 导出，单独选中的子视图不参与这次复制。
            let text = island.plain_text();
            Some(
                MarkdownNode::new(HTML_ISLAND_NODE_NAME, island)
                    .text(text)
                    .markdown(html.value.clone()),
            )
        },
    )
});

/// 一次渲染共用的样式与资源；HTML 块里嵌套的视图复用同一份。
#[derive(Clone)]
struct RenderContext {
    details_depth: usize,
    target: Option<usize>,
    outer_scroll: Option<gpui::WeakEntity<gpui::ScrollHandle>>,
    style: TextViewStyle,
    blockquote_style: StyleRefinement,
    list_style: StyleRefinement,
    plain_table_head: StyleRefinement,
    secondary_text: Hsla,
    focus_ring: Hsla,
    small_text: Pixels,
    code_actions: bool,
    images: Arc<HashMap<String, Arc<gpui::RenderImage>>>,
    repo_ctx: Option<MarkdownRepoContext>,
    on_open_url: Option<OpenExternalUrlFn>,
    internal_link: Option<InternalLink>,
}

impl RenderContext {
    fn markdown(&self, id: impl Into<ElementId>, source: impl Into<SharedString>) -> TextView {
        self.markdown_view(TextView::markdown(id, source))
    }

    fn markdown_view(&self, view: TextView) -> TextView {
        let nested = self.clone();
        let extensions = HTML_ISLAND_PARSER
            .clone()
            .block_renderer(HTML_ISLAND_NODE_NAME, move |node, window, cx| {
                nested.render_island(node, window, cx)
            });
        self.apply(view).markdown_extensions(extensions)
    }

    fn html(&self, id: impl Into<ElementId>, source: impl Into<SharedString>) -> TextView {
        self.apply(TextView::html(id, source))
    }

    fn apply(&self, view: TextView) -> TextView {
        let images = Arc::clone(&self.images);
        let repo_ctx = self.repo_ctx.clone();
        let opener = self.on_open_url.clone();
        let internal = self.internal_link.clone();
        let (text_size, text_color) = (self.small_text, self.secondary_text);
        view.style(self.style.clone())
            .blockquote_style(self.blockquote_style.clone())
            .list_style(self.list_style.clone())
            .selectable(true)
            .when(self.code_actions, |view| {
                view.code_block_actions(move |block, window, cx| {
                    use gpui_component::{
                        button::{Button, ButtonVariants as _},
                        Sizable as _,
                    };
                    let mark = window
                        .use_keyed_state("readme-copy-state", cx, |_, _| CopyMark::<()>::default());
                    let copied = mark.read(cx).is(&());
                    let code = block.code();
                    let label = t(
                        Locale::current(cx),
                        if copied {
                            "readme.copied"
                        } else {
                            "readme.copy"
                        },
                    );

                    h_flex()
                        .gap(px(6.))
                        .text_size(text_size)
                        .text_color(text_color)
                        .when_some(block.lang(), |row, lang| {
                            row.child(div().max_w(px(120.)).truncate().child(lang))
                        })
                        .child(
                            div()
                                .debug_selector(|| "detail-readme-code-copy".into())
                                .child(
                                    Button::new("readme-code-copy")
                                        .small()
                                        .ghost()
                                        .icon(copy_icon(copied, YeziIcon::Copy, px(13.), cx))
                                        .accessibility_label(label)
                                        .tooltip(label)
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            mark.update(cx, |state, cx| {
                                                CopyMark::copy(
                                                    state,
                                                    |s| s,
                                                    (),
                                                    code.to_string(),
                                                    cx,
                                                )
                                            });
                                        }),
                                ),
                        )
                })
            })
            .image_source(move |uri| {
                // ADR-0025 绝对兜底：只允许返还已验证本地文件 PathBuf，绝不透传任何远端 URL。
                if let Some(source) = images.get(uri.as_ref()) {
                    return ImageSource::Render(source.clone());
                }
                ImageSource::Custom(Arc::new(|_, _| None))
            })
            .on_link_click(move |href: &SharedString, _: &ClickEvent, window, cx| {
                if let Some(id) = href.strip_prefix('#') {
                    if let Some(handler) = &internal {
                        handler(id, cx);
                    }
                    return;
                }
                if let Some(safe) = validate_safe_external_url(href.as_ref(), repo_ctx.as_ref()) {
                    if let Some(opener) = &opener {
                        opener(&safe, window, cx);
                    } else {
                        open_safe_url_via_core(&safe, cx);
                    }
                }
            })
    }

    fn render_island(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> AnyElement {
        let key = node.source_range().map_or(0, |range| range.start);
        match node.data::<HtmlIsland>() {
            Some(HtmlIsland::PlainTable { html, centered }) => {
                let style = self
                    .style
                    .clone()
                    .with_table_head(self.plain_table_head.clone());
                div()
                    .w_full()
                    .when(*centered, |el| el.text_center())
                    .child(self.html(("md-table", key), html.clone()).style(style))
                    .into_any_element()
            }
            Some(HtmlIsland::Details {
                open,
                summary,
                body,
                sections,
            }) => {
                let mut context = self.clone();
                context.target = self
                    .target
                    .and_then(|offset| navigation::body_offset(node, body, offset));
                context.render_details(key, *open, summary, (body, sections), window, cx)
            }
            Some(HtmlIsland::ImageRow(row)) => self.render_image_row(key, row),
            None => div().into_any_element(),
        }
    }

    fn render_image_row(&self, key: usize, row: &ImageRow) -> AnyElement {
        let images = row.images.iter().enumerate().map(|(ix, (width, html))| {
            div()
                .w(gpui::relative(*width))
                .min_w_0()
                .child(self.html(("md-row-image", ix), html.clone()))
        });
        v_flex()
            .id(("md-image-row", key))
            .w_full()
            .gap(px(4.0))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap(px(4.0))
                    .map(|el| match row.align {
                        RowAlign::Start => el,
                        RowAlign::Center => el.justify_center(),
                        RowAlign::End => el.justify_end(),
                    })
                    .children(images),
            )
            .when_some(row.caption.clone(), |el, caption| {
                el.child(self.html(("md-row-caption", key), caption))
            })
            .into_any_element()
    }

    fn details_body(
        &self,
        body: &str,
        sections: &[std::ops::Range<usize>],
        cx: &App,
    ) -> AnyElement {
        let Some(scroll) = self.outer_scroll.as_ref().and_then(|s| s.upgrade()) else {
            return self
                .markdown("md-details-content", body.to_owned())
                .into_any_element();
        };
        let active = scroll.downgrade();
        let scroll = scroll.read(cx).clone();
        let target = self
            .target
            .filter(|offset| !markdown_html::inside_details(body, *offset));
        let selected = target.and_then(|offset| sections.iter().position(|r| r.contains(&offset)));
        v_flex()
            .w_full()
            .min_w_0()
            .children(sections.iter().enumerate().map(|(ix, range)| {
                let mut child = self.clone();
                child.target = self
                    .target
                    .filter(|t| range.contains(t))
                    .map(|t| t - range.start);
                let handle = scroll.clone();
                child
                    .markdown(("md-content", ix), body[range.clone()].to_owned())
                    .on_reveal(move |bounds, _, cx| scroll_to_line(&handle, bounds.top(), cx))
            }))
            .when_some(selected, |el, ix| {
                el.on_children_prepainted(move |children, window, _| {
                    if let Some(bounds) = children.get(ix).copied() {
                        let active = active.clone();
                        window.on_next_frame(move |_, cx| {
                            if let Some(scroll) = active.upgrade() {
                                scroll_to_line(&scroll.read(cx).clone(), bounds.top(), cx);
                            }
                        });
                    }
                })
            })
            .into_any_element()
    }

    fn render_details(
        &self,
        key: usize,
        open: bool,
        summary: &str,
        (body, sections): (&str, &[std::ops::Range<usize>]),
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // Each expanded body builds a full TextView on the UI thread's stack.
        if self.details_depth >= 8 {
            return div()
                .debug_selector(|| "md-details-plain".into())
                .w_full()
                .child(markdown_html::strip_tags(&format!("{summary}\n{body}")))
                .into_any_element();
        }
        let mut nested = self.clone();
        nested.details_depth += 1;
        let expanded = window.use_keyed_state(("md-details", key), cx, |_, _| open);
        if self.target.is_some() && !*expanded.read(cx) {
            expanded.update(cx, |value, _| *value = true);
        }
        let is_open = *expanded.read(cx);
        // 缺省标题与浏览器对无 `<summary>` 的 `<details>` 的处理一致。
        let summary = if summary.is_empty() {
            "Details"
        } else {
            summary
        };
        v_flex()
            .w_full()
            .gap(px(8.0))
            .child(
                h_flex()
                    .id(("md-details-summary", key))
                    .debug_selector(|| "md-details-summary".into())
                    .text_focus(self.focus_ring, markdown_html::strip_tags(summary))
                    .aria_expanded(is_open)
                    .gap(px(6.0))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        expanded.update(cx, |open, cx| {
                            *open = !*open;
                            cx.notify();
                        });
                    })
                    .child(
                        Icon::new(if is_open {
                            YeziIcon::ChevronDown
                        } else {
                            YeziIcon::ChevronRight
                        })
                        .size(px(14.0))
                        .flex_none()
                        .text_color(self.secondary_text),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            self.html(("md-details-title", key), summary.to_owned())
                                .selectable(false),
                        ),
                    )
                    .reveal_on_focus(),
            )
            .when(is_open && !body.is_empty(), |el| {
                el.child(
                    div()
                        .id(("md-details-container", key))
                        .debug_selector(|| "md-details-body".into())
                        .w_full()
                        .min_w_0()
                        .child(nested.details_body(body, sections, cx)),
                )
            })
            .into_any_element()
    }
}

impl MarkdownView {
    /// 取出本文引用的已落盘图片，并为缺失的图片排队下载。
    fn resolve_images(
        &self,
        urls: &[String],
        window: &mut Window,
        cx: &mut App,
    ) -> HashMap<String, Arc<gpui::RenderImage>> {
        let mut images = HashMap::new();
        let Some(cache) = self
            .asset_cache
            .clone()
            .or_else(|| AssetImageCache::try_global(cx))
        else {
            return images;
        };
        let app_id = self.repo_ctx.as_ref().and_then(|c| c.app_id.clone());
        let mut pending = Vec::new();
        for url in urls {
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
                    images.insert(url.clone(), image);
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
        images
    }

    fn text_style(&self, line_height: f32, cx: &App) -> TextViewStyle {
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let colors = cx.theme();
        let (border, radius) = (palette.border_subtle, theme.radii.sm);
        let heading_sizes = [
            theme.typography.xl,
            theme.typography.lg,
            theme.typography.md,
            theme.typography.base,
        ];

        let mut table = StyleRefinement::default().rounded(radius);
        let mut code_block = StyleRefinement::default()
            .rounded(radius)
            .px(px(12.0))
            .py(px(8.0))
            .text_size(theme.typography.sm);
        if self.readme_layout {
            table.overflow.x = Some(gpui::Overflow::Scroll);
            // 只给围栏操作留出一行；代码由 TextView 软换行，复制内容不含视觉折行。
            code_block = code_block.pt(px(40.));
        }

        TextViewStyle::default()
            .with_dark(theme.is_dark())
            .with_foreground(palette.text_primary)
            .with_muted_foreground(palette.text_secondary)
            .with_link(palette.brand_primary)
            .with_link_hover(colors.link_hover)
            .with_selection(colors.selection)
            .with_code_background(palette.bg_hover)
            .with_border(border)
            .with_paragraph_gap(rems(0.5))
            .with_heading(move |level| {
                let size = heading_sizes[usize::from(level.clamp(1, 4)) - 1];
                let heading = StyleRefinement::default()
                    .text_size(size)
                    .line_height(gpui::relative(line_height));
                if level <= 2 {
                    heading
                        .border_b_1()
                        .border_color(border)
                        .pb(px(6.0))
                        .mb(px(8.0))
                } else {
                    heading.pb(px(8.0))
                }
            })
            .with_code_block(code_block)
            .with_inline_code(gpui::HighlightStyle {
                background_color: Some(palette.bg_hover),
                ..Default::default()
            })
            .with_table(table)
            .with_table_head(
                StyleRefinement::default()
                    .bg(palette.bg_hover)
                    .text_color(palette.text_primary)
                    .font_weight(FONT_WEIGHT_SEMIBOLD),
            )
            .with_table_row_hover(colors.table_hover)
    }
}

impl RenderOnce for MarkdownView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = YeziTheme::global(cx);
        let is_dark = theme.is_dark();
        let (body_size, line_height) = if self.compact {
            (theme.typography.sm, 1.6)
        } else {
            (theme.typography.base, 1.65)
        };
        let prepared = self.source.prepare(
            self.repo_ctx.as_ref(),
            Locale::current(cx),
            is_dark,
            Some((window, cx)),
        );
        let images = Arc::new(self.resolve_images(&prepared.urls, window, cx));

        let outer_scroll = self.navigation.as_ref().map(|(nav, scroll)| {
            window
                .use_keyed_state(("md-outer-scroll", nav.state.entity_id()), cx, |_, _| {
                    scroll.clone()
                })
                .downgrade()
        });
        let style = self.text_style(line_height, cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let context = RenderContext {
            details_depth: 0,
            target: self
                .navigation
                .as_ref()
                .and_then(|(nav, _)| nav.pending.take()),
            outer_scroll,
            style,
            blockquote_style: StyleRefinement::default()
                .border_l_3()
                .border_color(palette.brand_primary)
                .pl(px(12.0))
                .text_color(palette.text_secondary),
            list_style: StyleRefinement::default().text_color(palette.text_primary),
            plain_table_head: StyleRefinement::default()
                .bg(gpui::transparent_black())
                .text_color(palette.text_primary),
            secondary_text: palette.text_secondary,
            focus_ring: palette.focus_ring,
            small_text: theme.typography.sm,
            code_actions: self.readme_layout,
            images,
            repo_ctx: self.repo_ctx,
            on_open_url: self.on_open_url,
            internal_link: self.internal_link,
        };

        div()
            .w_full()
            .text_size(body_size)
            .line_height(gpui::relative(line_height))
            .child(
                if let Some((nav, scroll)) = self.navigation {
                    context
                        .markdown_view(TextView::new(&nav.state))
                        .on_reveal(move |bounds, _, cx| scroll_to_line(&scroll, bounds.top(), cx))
                } else {
                    context.markdown(self.id, prepared.text)
                }
                .scrollable(self.scrollable),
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
        let first = doc.prepare(Some(&repo), Locale::EnUs, false, None);
        for _ in 0..10 {
            assert!(std::rc::Rc::ptr_eq(
                &first.urls,
                &doc.prepare(Some(&repo), Locale::EnUs, false, None).urls
            ));
        }
        assert_eq!(first.urls.len(), 1);
        let next = MarkdownRepoContext::new("owner", "two", "github.com", None);
        assert_ne!(
            first.urls,
            doc.prepare(Some(&next), Locale::EnUs, false, None).urls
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
        assert!(hit.markdown.contains(
            r#"<img src="https://pi.dev/logo-auto.svg" alt="pi logo" width="128" align="middle" />"#
        ));
        assert!(hit
            .markdown
            .contains("https://github.com/earendil-works/pi/blob/HEAD/CONTRIBUTING.md"));
        assert!(!hit.markdown.contains("javascript:"));

        // 独占一段的 logo 补零宽空格后才会随 `align` 居中；同段多枚徽章本就走行内排版。
        let mut blocks = hit.markdown.split("\n\n");
        assert!(blocks.next().unwrap().contains("\u{200B}</span></a>\n</p>"));
        assert!(!blocks.next().unwrap().contains('\u{200B}'));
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
        assert!(dark_out.markdown.contains(
            r#"<img src="https://example.com/dark.png" alt="Brand" width="160" align="middle" />"#
        ));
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
        assert!(light_out.markdown.contains(
            r#"<img src="https://example.com/light.png" alt="Brand" width="160" align="middle" />"#
        ));
    }

    #[test]
    fn dollar_signs_in_html_links_are_literal() {
        let html = r#"<a href="https://example.org/$HOME/$1">test</a>"#;
        assert_eq!(sanitize_html_links(html, None), html);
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
}

#[test]
fn readme_rules_are_local_to_app_detail() {
    let mut repo = MarkdownRepoContext::new("o", "r", "github.com", None);
    let sample = ":rocket:\n\n![shot](https://x/shot.png#gh-dark-mode-only)";
    let render = |ctx: &MarkdownRepoContext| {
        preprocess_markdown_for_render_with_theme(sample, Some(ctx), Locale::EnUs, false, |_| {
            CachedImageState::Reference
        })
        .markdown
    };
    let discussion = render(&repo);
    assert!(discussion.contains(":rocket:") && discussion.contains("shot.png"));
    repo.readme = true;
    assert_eq!(render(&repo).trim(), "🚀");
}
