//! 两端共用的 README 语义处理。保留 Markdown，由各自的渲染器负责布局和交互。
use ::markdown::{mdast::Node, ParseOptions};
use regex::Regex;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

static HTML_PICTURE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<picture\b[^>]*>(.*?)</picture>"#).expect("valid HTML_PICTURE_RE")
});

static HTML_SOURCE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<source\b([^>]*?)>"#).expect("valid HTML_SOURCE_RE"));

/// 匹配完整的 HTML 图片标签，第一组捕获属性部分。
pub static HTML_IMG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?is)<img\b([^>]*?)/?>"#).expect("valid HTML_IMG_RE"));

/// 图片源属性，未解码的值由 [`capture_attr`] 读取。
pub static HTML_SRC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_SRC_RE")
});

static HTML_SRCSET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bsrcset\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_SRCSET_RE")
});

static FALLBACK_CANDIDATES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\s+(?:srcset|sizes)\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#).unwrap()
});

static HTML_MEDIA_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bmedia\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`/]+))"#)
        .expect("valid HTML_MEDIA_RE")
});

/// 转义写入双引号 HTML 属性的文本。
pub fn escape_html_attr(raw: &str) -> String {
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

/// 解码 README 常用的 HTML 实体，不做 URL 校验。
pub fn unescape_basic_html_entities(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

/// 提取双引号、单引号或无引号属性值。
pub fn capture_attr<'a>(re: &Regex, attrs: &'a str) -> Option<&'a str> {
    re.captures(attrs)
        .and_then(|c| c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3)))
        .map(|m| m.as_str())
}

fn first_srcset_url(srcset: &str) -> Option<&str> {
    let srcset = srcset.trim_start();
    if srcset
        .get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
    {
        return srcset
            .split_whitespace()
            .next()
            .map(|s| s.trim_end_matches(','));
    }
    srcset
        .split(',')
        .next()
        .and_then(|entry| entry.split_whitespace().next())
        .filter(|s| !s.is_empty())
}

fn source_url(attrs: &str) -> Option<&str> {
    first_srcset_url(capture_attr(&HTML_SRCSET_RE, attrs)?)
}

/// 依次返回图片的 src 和每个 picture 内各 source 的首个 srcset 候选。
/// 保留实体和 data URL 内的逗号，由调用方解码、校验并决定是否加载。
pub fn html_image_candidates(input: &str) -> impl Iterator<Item = &str> {
    let images = HTML_IMG_RE
        .captures_iter(input)
        .filter_map(|img| capture_attr(&HTML_SRC_RE, img.get(1)?.as_str()));
    let sources = HTML_PICTURE_RE
        .captures_iter(input)
        .filter_map(|picture| picture.get(1).map(|m| m.as_str()))
        .flat_map(|inner| HTML_SOURCE_RE.captures_iter(inner))
        .filter_map(|source| source_url(source.get(1)?.as_str()));
    images.chain(sources)
}

/// 按围栏代码块（`` ``` `` / `~~~`）切分 Markdown，返回 `(是否为代码围栏段, 文本切片)`。
pub fn split_fenced_code_segments(source: &str) -> Vec<(bool, &str)> {
    let mut segments = Vec::new();
    let mut active_fence: Option<(u8, usize)> = None;
    let mut seg_start = 0usize;
    let mut cursor = 0usize;

    for line in source.split_inclusive('\n') {
        let trimmed_line = line.trim_end_matches(['\r', '\n']);
        // List items can indent their fences by more than three spaces.
        let rest = trimmed_line.trim_start_matches([' ', '\t']);
        let fence_marker = rest.as_bytes().first().copied().and_then(|ch| {
            if !matches!(ch, b'`' | b'~') {
                return None;
            }
            let count = rest.bytes().take_while(|&b| b == ch).count();
            (count >= 3).then_some((ch, count, &rest[count..]))
        });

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
pub fn resolve_html_pictures(input: &str, is_dark: bool) -> String {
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
                    if let Some(url) = source_url(attrs) {
                        matched_src = Some(unescape_basic_html_entities(url));
                        break;
                    }
                }
            }

            if let Some(img_caps) = HTML_IMG_RE.captures(inner) {
                let img_attrs = &img_caps[1];
                if let Some(src) = matched_src {
                    let escaped = escape_html_attr(&src);
                    let attrs = FALLBACK_CANDIDATES.replace_all(img_attrs, "");
                    let img_attrs = attrs.as_ref();
                    if HTML_SRC_RE.is_match(img_attrs) {
                        let replaced_attrs = HTML_SRC_RE
                            .replace(img_attrs, regex::NoExpand(&format!(r#"src="{escaped}""#)))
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

/// 在拆分 HTML 区域前按全文定义解析引用，图片与链接仍走统一的安全检查。
pub fn resolve_references(source: &str) -> Cow<'_, str> {
    use markdown::mdast::{Node, ReferenceKind};
    if !source.contains("]:") {
        return Cow::Borrowed(source);
    }
    let Ok(root) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) else {
        return Cow::Borrowed(source);
    };
    let mut defs = HashMap::new();
    let mut refs = Vec::new();
    let mut definitions = Vec::new();
    for node in nodes(&root) {
        match node {
            Node::Definition(d) => {
                if let Some(p) = node.position() {
                    definitions.push(p.start.offset);
                }
                defs.entry(&d.identifier).or_insert(d);
            }
            Node::LinkReference(link) => refs.push((node, &link.identifier, link.reference_kind)),
            Node::ImageReference(img) => refs.push((node, &img.identifier, img.reference_kind)),
            _ => {}
        }
    }
    // 短文档也会在 UI 线程预处理。按文档限制总增量，并只编码一次同名定义。
    let mut remaining = source.len().saturating_mul(4).clamp(8192, 512 * 1024);
    let mut encoded = HashMap::new();
    let mut edits = Vec::new();
    for (node, id, kind) in refs {
        let (Some(pos), Some(def)) = (node.position(), defs.get(id)) else {
            continue;
        };
        let end = pos.end.offset;
        let start = match kind {
            ReferenceKind::Shortcut => end,
            ReferenceKind::Collapsed => end - 2,
            ReferenceKind::Full => {
                let Some(ix) = source[pos.start.offset..end].rfind("][") else {
                    continue;
                };
                pos.start.offset + ix + 1
            }
        };
        let replacement = encoded.entry(id).or_insert_with(|| {
            let url = def
                .url
                .replace(' ', "%20")
                .replace('(', "%28")
                .replace(')', "%29")
                .replace('<', "%3C")
                .replace('>', "%3E");
            let title = def
                .title
                .as_ref()
                .map(|t| format!(" \"{}\"", t.replace('"', "&quot;")))
                .unwrap_or_default();
            format!("({url}{title})")
        });
        let Some(left) = remaining.checked_sub(replacement.len()) else {
            // 让超限文档按字面展示引用，避免下游 Markdown 解析器再次无界展开。
            let mut literal = String::with_capacity(source.len());
            let mut cursor = 0;
            for pos in definitions {
                literal.push_str(&source[cursor..pos]);
                literal.push('\\');
                cursor = pos;
            }
            literal.push_str(&source[cursor..]);
            return Cow::Owned(literal);
        };
        remaining = left;
        edits.push((start, end, id));
    }
    edits.sort_by_key(|edit| edit.0);
    let mut out = String::new();
    let mut cursor = 0;
    for (start, end, id) in edits {
        out.push_str(&source[cursor..start]);
        out.push_str(&encoded[id]);
        cursor = end;
    }
    out.push_str(&source[cursor..]);
    Cow::Owned(out)
}

#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct ReadmeHeading {
    pub id: String,
    pub title: String,
    /// 0 表示 HTML 命名锚点，只参与定位。
    pub level: u8,
    pub offset: usize,
}

#[derive(serde::Serialize)]
pub struct ReadmeDocument {
    pub markdown: String,
    pub headings: Vec<ReadmeHeading>,
}

pub fn prepare_readme(
    source: &str,
    owner: &str,
    repo: &str,
    host: &str,
    dark: bool,
) -> ReadmeDocument {
    let markdown = prepare_markdown(source, owner, repo, host, dark);
    let headings = readme_outline(&markdown);
    ReadmeDocument { markdown, headings }
}

static EMOJI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r":[a-zA-Z0-9_+-]{1,80}:").unwrap());
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<[^>]+>").unwrap());
static VERBATIM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^</?(?:pre|code|kbd|script|style|textarea)\b").unwrap());
static HTML_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)^<(a|img)\b(?:[^>"']|"[^"]*"|'[^']*')*?\s(?:href|src)\s*=\s*(?:"([^"]+)"|'([^']+)')"#).unwrap()
});
static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<(?:a|h[1-6]|div|span|p)\s[^>]*?\b(?:id|name)\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))"#).unwrap()
});
static HTML_HEADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<h([1-6])\b[^>]*>(.*?)</h[1-6]\s*>").unwrap());
static SLUG_EXCLUDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}\p{M}_ -]").unwrap());

fn relative_url(raw: &str, owner: &str, repo: &str, host: &str, image: bool) -> Option<String> {
    if raw.is_empty()
        || raw.starts_with(['#', '?'])
        || raw.starts_with("//")
        || raw.contains('\\')
        || raw.split('/').next()?.contains(':')
        || owner.is_empty()
        || repo.is_empty()
    {
        return None;
    }
    let host = if host.is_empty() { "github.com" } else { host };
    let action = if image { "raw" } else { "blob" };
    let base = if host.eq_ignore_ascii_case("github.com") && image {
        format!("https://raw.githubusercontent.com/{owner}/{repo}/HEAD/")
    } else if host.contains("gitlab") {
        format!("https://{host}/{owner}/{repo}/-/{action}/HEAD/")
    } else if host.eq_ignore_ascii_case("github.com") {
        format!("https://{host}/{owner}/{repo}/blob/HEAD/")
    } else {
        let path = if image { "raw" } else { "src" };
        format!("https://{host}/{owner}/{repo}/{path}/branch/main/")
    };
    // 先在仓库根路径内规整 ..，不能让它吞掉分支名。
    let path = reqwest::Url::parse("https://repo.invalid/")
        .ok()?
        .join(raw.trim_start_matches('/'))
        .ok()?;
    let tail = path.as_str().strip_prefix("https://repo.invalid/")?;
    Some(
        format!("{base}{tail}")
            .replace('(', "%28")
            .replace(')', "%29"),
    )
}

fn replace_emoji(text: &str) -> Cow<'_, str> {
    EMOJI.replace_all(text, |m: &regex::Captures| {
        let name = &m[0];
        emojis::get_by_shortcode(&name[1..name.len() - 1])
            .map_or(name, |e| e.as_str())
            .to_owned()
    })
}

pub fn is_readme_badge(url: &str) -> bool {
    let url = url.to_ascii_lowercase();
    crate::config::get_project_config()
        .catalog
        .readme_badge_markers
        .iter()
        .any(|marker| url.contains(&marker.to_ascii_lowercase()))
}

fn themed_image(url: &str, dark: bool) -> bool {
    !url.ends_with(if dark {
        "#gh-light-mode-only"
    } else {
        "#gh-dark-mode-only"
    })
}

/// 只替换 destination，保留原始标签、标题和尖括号。AST 的 URL 已解码实体。
fn destination(raw: &str, definition: bool) -> Option<std::ops::Range<usize>> {
    let mut depth = 0usize;
    let mut escaped = false;
    for (i, c) in raw.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => escaped = true,
            '[' => depth += 1,
            ']' if depth > 0 => {
                depth -= 1;
                if depth != 0 {
                    continue;
                }
                let tail = raw[i + 1..]
                    .strip_prefix(if definition { ':' } else { '(' })?
                    .trim_start();
                let angled = tail.starts_with('<');
                let tail = tail.strip_prefix('<').unwrap_or(tail);
                let start = raw.len() - tail.len();
                let mut parens = 0usize;
                for (j, ch) in tail.char_indices() {
                    if escaped {
                        escaped = false;
                        continue;
                    }
                    if ch == '\\' {
                        escaped = true;
                        continue;
                    }
                    if angled {
                        if ch == '>' {
                            return Some(start..start + j);
                        }
                    } else if ch.is_ascii_whitespace() || (ch == ')' && parens == 0) {
                        return Some(start..start + j);
                    } else if ch == '(' {
                        parens += 1;
                    } else if ch == ')' {
                        parens -= 1;
                    }
                }
                return definition.then_some(start..raw.len());
            }
            _ => {}
        }
    }
    None
}

fn nodes(root: &Node) -> impl Iterator<Item = &Node> {
    let mut stack = vec![root];
    std::iter::from_fn(move || {
        let node = stack.pop()?;
        if let Some(children) = node.children() {
            stack.extend(children.iter().rev());
        }
        Some(node)
    })
}

/// 保护行内代码、缩进代码及引用块里的围栏，避免图片预处理修改示例。
pub fn split_code_segments(source: &str) -> Vec<(bool, &str)> {
    if !source.contains(['<', '!', '['])
        || (!source.contains(['~', '`', '\t']) && !source.contains("    "))
    {
        return split_fenced_code_segments(source);
    }
    let Ok(tree) = ::markdown::to_mdast(source, &ParseOptions::gfm()) else {
        return split_fenced_code_segments(source);
    };
    let mut segments = Vec::new();
    let mut cursor = 0;
    for node in nodes(&tree) {
        if !matches!(node, Node::Code(_) | Node::InlineCode(_)) {
            continue;
        }
        let Some(pos) = node.position() else { continue };
        let (start, end) = (pos.start.offset, pos.end.offset);
        if matches!(node, Node::InlineCode(_)) && !source[start..end].contains(['<', '!', '[']) {
            continue;
        }
        if start > cursor {
            segments.push((false, &source[cursor..start]));
        }
        segments.push((true, &source[start..end]));
        cursor = end;
    }
    if cursor < source.len() {
        segments.push((false, &source[cursor..]));
    }
    segments
}

pub fn prepare_markdown(source: &str, owner: &str, repo: &str, host: &str, dark: bool) -> String {
    let source = resolve_references(source);
    let text = if source.to_ascii_lowercase().contains("<picture") {
        split_code_segments(&source)
            .into_iter()
            .map(|(code, segment)| {
                if code {
                    segment.to_string()
                } else {
                    resolve_html_pictures(segment, dark)
                }
            })
            .collect()
    } else {
        source.into_owned()
    };
    rewrite(text, owner, repo, host, Some(dark))
}

pub(super) fn rewrite_images(source: &str, owner: &str, repo: &str) -> String {
    if !source.contains('!') && !source.contains('<') {
        return source.to_string();
    }
    rewrite(source.to_owned(), owner, repo, "github.com", None)
}

// 入库只规整图片。主题、链接和可见文字由展示阶段按当前文档处理。
fn rewrite(text: String, owner: &str, repo: &str, host: &str, theme: Option<bool>) -> String {
    // 把块级 HTML 拆为标签和文本节点，混排时仍能识别 Markdown 图片和代码。
    let mut options = ParseOptions::gfm();
    options.constructs.html_flow = false;
    let Ok(tree) = ::markdown::to_mdast(&text, &options) else {
        return text;
    };
    let mut images = HashSet::new();
    let mut links = HashSet::new();
    if theme.is_none() && text.contains("]:") {
        for node in nodes(&tree) {
            match node {
                Node::ImageReference(r) => {
                    images.insert(&r.identifier);
                }
                Node::LinkReference(r) => {
                    links.insert(&r.identifier);
                }
                _ => {}
            }
        }
    }
    let resolve = |url: &str, image: bool| {
        if theme.is_none() || (image && super::markdown::is_http_url(url)) {
            if !image || url.starts_with("//") {
                return None;
            }
            let value = super::CatalogService::clean_image_url(url, owner, repo);
            return (value != url).then_some(value);
        }
        relative_url(url, owner, repo, host, image)
    };
    let mut edits = Vec::new();
    let mut verbatim = 0usize;
    for node in nodes(&tree) {
        let Some(pos) = node.position() else { continue };
        let (start, end) = (pos.start.offset, pos.end.offset);
        let raw = &text[start..end];
        match node {
            Node::Text(_) if verbatim == 0 && theme.is_some() && raw.contains(':') => {
                if let Cow::Owned(value) = replace_emoji(raw) {
                    edits.push((start, end, value));
                }
            }
            Node::Html(_) if VERBATIM.is_match(raw) => {
                if raw.starts_with("</") {
                    verbatim = verbatim.saturating_sub(1);
                } else if !raw.ends_with("/>") {
                    verbatim += 1;
                }
            }
            Node::Html(_) if verbatim == 0 => {
                let Some(link) = HTML_LINK.captures(raw) else {
                    continue;
                };
                let Some(dest) = link.get(2).or_else(|| link.get(3)) else {
                    continue;
                };
                let image = link[1].eq_ignore_ascii_case("img");
                let url = unescape_basic_html_entities(dest.as_str());
                if image && theme.is_some_and(|dark| !themed_image(&url, dark)) {
                    edits.push((start, end, String::new()));
                } else if let Some(value) = resolve(&url, image) {
                    edits.push((
                        start + dest.start(),
                        start + dest.end(),
                        escape_html_attr(&value).replace('\'', "&#39;"),
                    ));
                }
            }
            _ if verbatim > 0 => {}
            _ => {
                let (url, image) = match node {
                    Node::Image(img) => (&img.url, true),
                    Node::Link(link) if theme.is_some() => (&link.url, false),
                    Node::Definition(d)
                        if images.contains(&d.identifier) && !links.contains(&d.identifier) =>
                    {
                        (&d.url, true)
                    }
                    _ => continue,
                };
                if image && theme.is_some_and(|dark| !themed_image(url, dark)) {
                    edits.push((start, end, String::new()));
                } else if let Some(value) = resolve(url, image) {
                    if let Some(range) = destination(raw, matches!(node, Node::Definition(_))) {
                        edits.push((start + range.start, start + range.end, value));
                    }
                }
            }
        }
    }
    if edits.is_empty() {
        return text;
    }
    edits.sort_by_key(|e| e.0);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for (start, end, value) in edits {
        if start < cursor {
            continue;
        }
        out.push_str(&text[cursor..start]);
        out.push_str(&value);
        cursor = end;
    }
    out.push_str(&text[cursor..]);
    out
}

pub fn readme_outline(source: &str) -> Vec<ReadmeHeading> {
    let Ok(tree) = ::markdown::to_mdast(source, &ParseOptions::gfm()) else {
        return vec![];
    };
    let mut result = Vec::new();
    let mut counts = HashMap::new();
    let mut used = HashSet::new();
    for node in nodes(&tree) {
        if let Node::Html(html) = node {
            for cap in ANCHOR.captures_iter(&html.value) {
                if let Some(id) = cap.get(1).or_else(|| cap.get(2)).or_else(|| cap.get(3)) {
                    used.insert(unescape_basic_html_entities(id.as_str()));
                }
            }
        }
    }
    let mut slug = |title: &str| {
        let base = SLUG_EXCLUDE
            .replace_all(&title.to_lowercase(), "")
            .replace(' ', "-");
        let base = if base.is_empty() {
            "readme-heading".to_owned()
        } else {
            base
        };
        let n = counts.entry(base.clone()).or_insert(0);
        let mut id = base.clone();
        while !used.insert(id.clone()) {
            *n += 1;
            id = format!("{base}-{n}");
        }
        id
    };
    for node in nodes(&tree) {
        let Some(pos) = node.position() else { continue };
        let offset = pos.start.offset;
        match node {
            Node::Heading(h) => {
                let title = TAGS.replace_all(&node.to_string(), "").trim().to_owned();
                if title.is_empty() {
                    continue;
                }
                let id = slug(&title);
                result.push(ReadmeHeading {
                    id,
                    title,
                    level: h.depth,
                    offset: h
                        .children
                        .first()
                        .and_then(Node::position)
                        .map_or(offset, |p| p.start.offset),
                });
            }
            Node::Html(html) => {
                for tag in HTML_HEADING.captures_iter(&html.value) {
                    let title = unescape_basic_html_entities(TAGS.replace_all(&tag[2], "").trim());
                    if title.is_empty() {
                        continue;
                    }
                    let id = ANCHOR
                        .captures(tag[0].split_once('>').map_or(&tag[0], |(open, _)| open))
                        .and_then(|c| c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3)))
                        .map(|id| unescape_basic_html_entities(id.as_str()))
                        .unwrap_or_else(|| slug(&title));
                    result.push(ReadmeHeading {
                        id,
                        title,
                        level: tag[1].parse().unwrap_or(1),
                        offset: offset + tag.get(2).unwrap().start(),
                    });
                }
                for cap in ANCHOR.captures_iter(&html.value) {
                    if let Some(value) = cap.get(1).or_else(|| cap.get(2)).or_else(|| cap.get(3)) {
                        result.push(ReadmeHeading {
                            id: unescape_basic_html_entities(value.as_str()),
                            title: String::new(),
                            level: 0,
                            offset: offset + cap.get(0).unwrap().start(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    result.sort_by_key(|h| h.offset);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picture_candidates_keep_data_payloads_and_attribute_entities() {
        let html = r#"<picture>
<source media='(prefers-color-scheme: dark)' srcset=" DaTa:image/png;base64,AAAA 1x, dark.png 2x">
<source media='(prefers-color-scheme: light)' srcset='day.png?a=1&amp;b=2, day2.png 2x'>
<img src=fallback.png></picture><source srcset="outside.png">"#;
        assert_eq!(
            html_image_candidates(html).collect::<Vec<_>>(),
            [
                "fallback.png",
                "DaTa:image/png;base64,AAAA",
                "day.png?a=1&amp;b=2"
            ]
        );
        assert_eq!(
            resolve_html_pictures(html, true),
            r#"<img src="DaTa:image/png;base64,AAAA"><source srcset="outside.png">"#
        );
        assert_eq!(
            resolve_html_pictures(html, false),
            r#"<img src="day.png?a=1&amp;b=2"><source srcset="outside.png">"#
        );
    }

    #[test]
    fn document_handles_html_anchors_and_theme_suffixes() {
        let src = r#"<div align="center"><h1>A &amp; B</h1><h3 id="here">嵌套</h3></div>

![a](img/a.png#gh-dark-mode-only)
![b](img/b.png#gh-light-mode-only)"#;
        let stored = super::super::CatalogService::rewrite_readme_images(src, "o", "r");
        let doc = prepare_readme(&stored, "o", "r", "github.com", true);
        assert_eq!(
            doc.headings
                .iter()
                .filter(|h| h.level > 0)
                .map(|h| h.id.as_str())
                .collect::<Vec<_>>(),
            ["a--b", "here"]
        );
        assert!(!doc.markdown.contains("img/b.png"));
        assert!(doc.markdown.contains("img/a.png"));
    }

    #[test]
    fn repeated_definitions_are_bounded_for_both_renderers() {
        let md = format!(
            "{}\n\n[d]: foo.md \"{}\"",
            "[x][d] ".repeat(128),
            "t".repeat(2048)
        );
        let limited = resolve_references(&md);
        assert!(limited.len() <= md.len() + 1);
        assert!(limited.contains("[x][d]"));
        assert!(!::markdown::to_html(&limited).contains("<a href="));
    }

    #[test]
    fn destination_rewrites_preserve_titles_code_and_footnotes() {
        let input = concat!(
            "[Open](guide.md \"guide.md\") [x](docs/a&amp;b.md)\n\n",
            "![demo](img.png?x=1#gh-dark-mode-only)\n\n",
            "See [^file]\n\n[^file]: example.png here\n\n",
            "`<picture><img src=\"a.png\"></picture>`\n\n",
            "> ~~~html\n> <picture><img src=\"b.png\"></picture>\n> ~~~"
        );
        let stored = super::super::CatalogService::rewrite_readme_images(input, "o", "r");
        let md = prepare_markdown(&stored, "o", "r", "github.com", true);
        assert!(md.contains("[Open](https://github.com/o/r/blob/HEAD/guide.md \"guide.md\")"));
        assert!(md.contains("/HEAD/docs/a&b.md)"));
        assert!(md.contains("/HEAD/img.png?x=1#gh-dark-mode-only"));
        assert!(md.ends_with(input.split_once("See ").unwrap().1));
    }

    #[test]
    fn links_and_images_can_share_a_reference_without_changing_each_other() {
        let raw = "[doc][x] ![pic][x]\n\n[x]: docs/image.png \"docs/image.png\"";
        let stored = super::super::CatalogService::rewrite_readme_images(raw, "o", "r");
        assert_eq!(stored, raw);
        let md = prepare_markdown(&stored, "o", "r", "github.com", false);
        assert!(md
            .contains("[doc](https://github.com/o/r/blob/HEAD/docs/image.png \"docs/image.png\")"));
        assert!(md.contains(
            "![pic](https://raw.githubusercontent.com/o/r/HEAD/docs/image.png \"docs/image.png\")"
        ));
    }

    #[test]
    fn explicit_names_are_reserved_across_the_entire_document() {
        let h = readme_outline(
            "## Setup\n\n<h2 id=\"setup\">Installation</h2>\n\n## 🚀\n\n<a name='setup-1'></a>",
        );
        let ids: Vec<_> = h
            .iter()
            .filter(|h| h.level > 0)
            .map(|h| h.id.as_str())
            .collect();
        assert_eq!(ids, ["setup-2", "setup", "readme-heading"]);
    }

    #[test]
    fn html_text_only_and_theme_candidates() {
        let input = r#"<div title="> :rocket:">:rocket:<code>:rocket:</code></div>
<picture><source media="(prefers-color-scheme: dark)" srcset="dark.svg"><img src="day.svg" srcset="day2.svg 2x" sizes="50px"></picture>"#;
        let md = prepare_markdown(input, "o", "r", "github.com", true);
        assert!(
            md.contains(r#"title="> :rocket:">🚀<code>:rocket:</code>"#),
            "{md}"
        );
        assert!(md.contains("dark.svg") && !md.contains("day") && !md.contains("sizes="));
    }

    #[test]
    fn headings_links_emoji_and_code() {
        let md = "# 中文 **A**!\n\n# 中文 A!\n\n<a name=\"top\"></a>\n\n:rocket: [docs][d] ![shot](../img.png)\n\n[d]: ./doc/guide.md#part\n\n```text\n# Hide :rocket:\n```\n";
        let doc = prepare_readme(md, "acme", "app", "github.com", false);
        assert_eq!(
            doc.headings
                .iter()
                .map(|h| h.id.as_str())
                .collect::<Vec<_>>(),
            ["中文-a", "中文-a-1", "top"]
        );
        assert!(doc
            .markdown
            .contains("🚀 [docs](https://github.com/acme/app/blob/HEAD/doc/guide.md#part)"));
        assert!(doc
            .markdown
            .contains("https://raw.githubusercontent.com/acme/app/HEAD/img.png"));
        assert!(doc.markdown.contains("# Hide :rocket:"));
    }
    #[test]
    fn fetch_preserves_docs_and_theme_selection_is_reversible() {
        let sample = "[docs]: docs/a.md#x\n[badge]: icon.png\n\n![badge][badge]";
        let stored = super::super::CatalogService::rewrite_readme_images(sample, "o", "r");
        assert!(stored.starts_with("[docs]: docs/a.md#x\n[badge]: https://raw."));
        let md = r#"<picture><source media="(prefers-color-scheme: dark)" srcset="night.svg"><img src="day.svg"></picture>"#;
        for (dark, expected) in [(true, "night.svg"), (false, "day.svg")] {
            assert!(prepare_markdown(md, "o", "r", "gitlab.com", dark)
                .contains(&format!("/-/raw/HEAD/{expected}")));
        }
    }
}
