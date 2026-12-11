//! 原生 GPUI Markdown 渲染组件（基于 `gpui_component::text::TextView`）：
//! - 严格遵守 ADR-0025：所有插图经 [`AssetImageCache`] 调用 `yezi-core` 磁盘缓存后以本地 `PathBuf` 渲染，
//!   绝不向 GPUI 图像管线传入 `http(s)://` 或 `data:` 地址；
//! - 支持 GitHub Alerts、多语言/仓库相对路径解析、Tree-sitter 浅/深色代码高亮与安全外链校验。

use crate::app_runtime::YeziGlobal;
use crate::i18n::{t, t_args, Locale};
use crate::stores::{is_local_image_path, is_remote_http_url, AssetImageCache};
use crate::theme::YeziTheme;
use gpui::{
    rems, App, ClickEvent, ElementId, Entity, ImageSource, IntoElement, RenderOnce, SharedString,
    Styled as _, Window,
};
use gpui_component::highlighter::HighlightTheme;
use gpui_component::text::{TextView, TextViewStyle};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use yezi_core::github::CatalogService;

static MD_IMG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"!\[([^\]]*)\]\((\s*<)?([^\s\)>]+)(>)?(\s+[^\)]*)?\)"#).expect("valid MD_IMG_RE")
});

static HTML_IMG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<img\b([^>]*?)>"#).expect("valid HTML_IMG_RE"));

static HTML_SRC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#)
        .expect("valid HTML_SRC_RE")
});

static HTML_ALT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\balt\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#)
        .expect("valid HTML_ALT_RE")
});

static MD_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(\[[^\]]+\]\()(\s*<)?([^\s\)>]+)(>)?(\s+[^\)]*)?(\))"#).expect("valid MD_LINK_RE")
});

static ALERT_BLOCK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?im)^>\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\][^\n]*\n((?:^>[^\n]*\n?)*)"#)
        .expect("valid ALERT_BLOCK_RE")
});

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

/// 提取 Markdown（含内嵌 HTML `<img>`）中全部去重后的远端图片 URL。
pub fn extract_markdown_image_urls(
    markdown: &str,
    repo_ctx: Option<&MarkdownRepoContext>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for caps in MD_IMG_RE.captures_iter(markdown) {
        if let Some(resolved) = resolve_markdown_image_url(&caps[3], repo_ctx) {
            if seen.insert(resolved.clone()) {
                out.push(resolved);
            }
        }
    }
    for caps in HTML_IMG_RE.captures_iter(markdown) {
        let attrs = &caps[1];
        if let Some(src_caps) = HTML_SRC_RE.captures(attrs) {
            let src = src_caps
                .get(1)
                .or_else(|| src_caps.get(2))
                .or_else(|| src_caps.get(3))
                .map(|m| m.as_str())
                .unwrap_or("");
            if let Some(resolved) = resolve_markdown_image_url(src, repo_ctx) {
                if seen.insert(resolved.clone()) {
                    out.push(resolved);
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
struct ImageRewriter<'a, F: Fn(&str) -> CachedImageState> {
    repo_ctx: Option<&'a MarkdownRepoContext>,
    locale: Locale,
    lookup: F,
    local_images: HashMap<String, PathBuf>,
    urls_to_fetch: Vec<String>,
    seen_fetch: HashSet<String>,
}

impl<F: Fn(&str) -> CachedImageState> ImageRewriter<'_, F> {
    fn replace(&mut self, alt: &str, raw_url: &str) -> String {
        let locale = self.locale;
        let clean_alt = alt.trim();
        let Some(resolved_url) = resolve_markdown_image_url(raw_url, self.repo_ctx) else {
            return if clean_alt.is_empty() {
                String::new()
            } else {
                format!("[{clean_alt}]")
            };
        };

        match (self.lookup)(&resolved_url) {
            CachedImageState::Ready(path) if is_local_image_path(&path) => {
                self.local_images.insert(resolved_url.clone(), path);
                format!("![{clean_alt}]({resolved_url})")
            }
            CachedImageState::Ready(_) | CachedImageState::Loading => {
                if self.seen_fetch.insert(resolved_url.clone()) {
                    self.urls_to_fetch.push(resolved_url);
                }
                if clean_alt.is_empty() {
                    format!("*{}*", t(locale, "app.loading"))
                } else {
                    format!("*{clean_alt} · {}*", t(locale, "app.loading"))
                }
            }
            CachedImageState::Failed => {
                if clean_alt.is_empty() {
                    let msg = t_args(
                        locale,
                        "detail.readme.image_load_failed",
                        &[("name", "image")],
                    );
                    format!("*[{msg}]*")
                } else {
                    format!("[{clean_alt}]")
                }
            }
        }
    }
}

/// 预处理 Markdown：展开 GitHub Alerts、改写图片为缓存本地映射或加载/失败占位、清洗危险链接。
pub fn preprocess_markdown_for_render(
    raw_markdown: &str,
    repo_ctx: Option<&MarkdownRepoContext>,
    locale: Locale,
    lookup: impl Fn(&str) -> CachedImageState,
) -> PreparedMarkdown {
    let mut images = ImageRewriter {
        repo_ctx,
        locale,
        lookup,
        local_images: HashMap::new(),
        urls_to_fetch: Vec::new(),
        seen_fetch: HashSet::new(),
    };

    let with_alerts = preprocess_github_alerts(raw_markdown, locale);

    // 1. 改写 HTML <img> 标签（必须在 Markdown ![alt](url) 前完成，再统一经 TextView 渲染）。
    let html_rewritten = HTML_IMG_RE.replace_all(&with_alerts, |caps: &regex::Captures| {
        let attrs = &caps[1];
        let src = HTML_SRC_RE
            .captures(attrs)
            .and_then(|c| c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3)))
            .map(|m| m.as_str())
            .unwrap_or("");
        let alt = HTML_ALT_RE
            .captures(attrs)
            .and_then(|c| c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3)))
            .map(|m| m.as_str())
            .unwrap_or("");
        images.replace(alt, src)
    });

    // 2. 改写 Markdown 图片语法 ![alt](url)。
    let md_img_rewritten = MD_IMG_RE.replace_all(&html_rewritten, |caps: &regex::Captures| {
        let alt = &caps[1];
        let raw_url = &caps[3];
        images.replace(alt, raw_url)
    });

    // 3. 拦截危险链接协议（保留已解析本地图片的 ![alt](url) 不受影响）。
    let sanitized_links = MD_LINK_RE.replace_all(&md_img_rewritten, |caps: &regex::Captures| {
        let full_start = caps.get(0).map(|m| m.start()).unwrap_or(0);
        if full_start > 0 && md_img_rewritten.as_bytes()[full_start - 1] == b'!' {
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
            // 去除危险链接地址，仅保留文本标签
            let label = prefix
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix("]("))
                .unwrap_or(prefix);
            label.to_string()
        }
    });

    PreparedMarkdown {
        markdown: sanitized_links.into_owned(),
        local_images: images.local_images,
        urls_to_fetch: images.urls_to_fetch,
    }
}

pub type OpenExternalUrlFn = Arc<dyn Fn(&str, &mut Window, &mut App) + Send + Sync>;

/// 原生 Markdown 富文本视图：封装 `gpui_component::text::TextView`、`AssetImageCache` 零直连图片代理与安全外链点击。
#[derive(IntoElement)]
pub struct MarkdownView {
    id: ElementId,
    source: SharedString,
    repo_ctx: Option<MarkdownRepoContext>,
    asset_cache: Option<Entity<AssetImageCache>>,
    scrollable: bool,
    on_open_url: Option<OpenExternalUrlFn>,
}

impl MarkdownView {
    pub fn new(id: impl Into<ElementId>, source: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            repo_ctx: None,
            asset_cache: None,
            scrollable: false,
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
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (is_dark, code_bg, code_border, inline_bg) = {
            let theme = YeziTheme::global(cx);
            let palette = &theme.palette;
            (
                theme.is_dark(),
                palette.card_bg_subtle,
                palette.border_subtle,
                palette.bg_hover,
            )
        };
        let locale = Locale::current(cx);

        let cache_ref = self
            .asset_cache
            .clone()
            .or_else(|| AssetImageCache::try_global(cx));
        let has_core = YeziGlobal::try_global(cx).is_some();

        let prepared = preprocess_markdown_for_render(
            self.source.as_ref(),
            self.repo_ctx.as_ref(),
            locale,
            |url| {
                let Some(cache) = &cache_ref else {
                    return CachedImageState::Loading;
                };
                let guard = cache.read(cx);
                if let Some(path) = guard.peek_cached(url) {
                    if is_local_image_path(&path) && path.is_file() {
                        return CachedImageState::Ready(path);
                    }
                }
                if guard.is_failed_backoff(url) {
                    return CachedImageState::Failed;
                }
                CachedImageState::Loading
            },
        );

        if !prepared.urls_to_fetch.is_empty() && has_core {
            if let Some(cache) = cache_ref.clone() {
                let app_id = self.repo_ctx.as_ref().and_then(|c| c.app_id.clone());
                let urls = prepared.urls_to_fetch.clone();
                cx.defer(move |cx| {
                    cache.update(cx, |c, cx| {
                        for url in urls {
                            if c.should_request_cached(&url) {
                                c.ensure_cached(&url, app_id.as_deref(), cx);
                            }
                        }
                    });
                });
            }
        }

        let local_images = Arc::new(prepared.local_images);
        let ctx_for_links = self.repo_ctx.clone();
        let custom_opener = self.on_open_url.clone();

        let style = TextViewStyle {
            paragraph_gap: rems(0.65),
            is_dark,
            highlight_theme: if is_dark {
                HighlightTheme::default_dark()
            } else {
                HighlightTheme::default_light()
            },
            code_block: gpui::StyleRefinement::default()
                .bg(code_bg)
                .border_1()
                .border_color(code_border),
            inline_code: gpui::HighlightStyle {
                background_color: Some(inline_bg),
                ..Default::default()
            },
            ..Default::default()
        };

        TextView::markdown(self.id, prepared.markdown)
            .style(style)
            .selectable(true)
            .scrollable(self.scrollable)
            .image_source(move |uri| {
                // ADR-0025 绝对兜底：只允许返还已验证本地文件 PathBuf，绝不透传任何远端 URL。
                if let Some(local_path) = local_images.get(uri.as_ref()) {
                    if is_local_image_path(local_path) && local_path.is_file() {
                        return ImageSource::from(local_path.clone());
                    }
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
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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

        let prepared = preprocess_markdown_for_render(md, Some(&ctx), Locale::EnUs, |url| {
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

        let sanitized = preprocess_markdown_for_render(
            "Click [XSS](javascript:alert(1)) or [Docs](./README.md)",
            Some(&ctx),
            Locale::EnUs,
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
        let miss = preprocess_markdown_for_render(&md, None, Locale::EnUs, |u| lookup(&cache, u));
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
        let hit = preprocess_markdown_for_render(&md, None, Locale::EnUs, |u| lookup(&cache, u));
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
        let refreshed =
            preprocess_markdown_for_render(&md, None, Locale::EnUs, |u| lookup(&cache, u));
        assert_eq!(refreshed.urls_to_fetch, vec![camo_url, shields_url]);
        assert_eq!(
            refreshed.local_images.get(workflow_url),
            Some(&workflow_svg)
        );
    }
}
