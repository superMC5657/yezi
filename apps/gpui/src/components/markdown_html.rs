//! README 内嵌 HTML 的规整。
//!
//! CommonMark 的 HTML 块遇空行即结束，`TextView` 又逐块解析 HTML：写在多块里的 `<table>`、
//! `<details>` 会散架，`<div align>` 的配对也只认独占一块的标签。这里在解析前把它们改写成
//! `TextView` 能整体识别的形状，并从中识别需要自绘的块（[`HtmlIsland`]）。

use regex::Regex;
use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

/// 零宽空格。`TextView` 对只含一张图片的段落不应用 `text-align`，补一个不可见字符后走行内排版。
const ZERO_WIDTH_SPACE: char = '\u{200B}';

/// 会被空行切断、需要合并成一块的容器。
const REGION_TAGS: [&str; 2] = ["table", "details"];

/// 表格里 `width="100%"` 的图片按这个像素宽度撑开列。
const TABLE_IMAGE_FULL_WIDTH: f32 = 480.0;

/// 单个标签的长度上限；缺右引号的标签不必一路扫到文末。
const MAX_TAG_LEN: usize = 8 * 1024;

/// 图片紧邻这些标签时视为独占一个块。
const BLOCK_TAGS: [&str; 20] = [
    "p",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "table",
    "tr",
    "td",
    "th",
    "ul",
    "li",
    "blockquote",
    "details",
    "summary",
    "figure",
    "section",
    "hr",
];

static MD_IMAGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[!\[[^\]]*\]\([^)\n]*\)\]\([^)\n]*\)|!\[[^\]]*\]\([^)\n]*\)")
        .expect("valid MD_IMAGE_RE")
});

static PRE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<pre\b.*?</pre\s*>").expect("valid PRE_RE"));

static BLANK_LINES_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n(?:[ \t\r]*\n)+").expect("valid BLANK_LINES_RE"));

static TH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<th[\s>]").expect("valid TH_RE"));

static CELL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<td\b([^>]*)>").expect("valid CELL_RE"));

static ALIGN_CENTER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\balign\s*=\s*["']?center\b"#).expect("valid ALIGN_CENTER_RE")
});

static OPEN_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\sopen(?:[\s=/>]|$)").expect("valid OPEN_ATTR_RE"));

static ANY_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").expect("valid ANY_TAG_RE"));

/// 百分比宽度：`width="49%"` 或 `style` 里的 `width: 49%`（不含 `max-width`）。
static PERCENT_WIDTH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:(?P<attr>\s)width\s*=\s*["']?\s*(?P<a>[0-9.]+)\s*%\s*["']?|(?P<css>[\s";])width\s*:\s*(?P<c>[0-9.]+)\s*%)"#,
    )
    .expect("valid PERCENT_WIDTH_RE")
});

static ALIGN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\salign\s*=\s*["']?(center|right)\b"#).expect("valid ALIGN_RE")
});

/// 需要自绘而非交给 `TextView` 默认渲染的 HTML 块。
#[derive(Debug, Clone, PartialEq)]
pub(super) enum HtmlIsland {
    /// 没有表头的表格：`TextView` 会把首行当表头着色。
    PlainTable { html: String, centered: bool },
    /// 可折叠段落；`body` 是可继续按 Markdown 解析的正文。
    Details {
        open: bool,
        summary: String,
        body: String,
        sections: Vec<Range<usize>>,
    },
    /// 按容器宽度的百分比并排的图片；`TextView` 的行内排版会把百分比当成行高的比例。
    ImageRow(ImageRow),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct ImageRow {
    pub(super) align: RowAlign,
    /// 每张图占容器宽度的比例，以及撑满自身格子的 `<img>`（含链接）。
    pub(super) images: Vec<(f32, String)>,
    /// 图片之后的说明文字，仍包在原来的块标签里。
    pub(super) caption: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowAlign {
    Start,
    Center,
    End,
}

impl HtmlIsland {
    pub(super) fn parse(html: &str) -> Option<Self> {
        let html = html.trim();
        if let Some(row) = ImageRow::parse(html) {
            return Some(Self::ImageRow(row));
        }
        let whole = 0..html.len();
        if !matches!(find_regions(html).as_slice(), [region] if *region == whole) {
            return None;
        }
        let opening = parse_tag(html, 0)?;
        if opening.name == "table" {
            if TH_RE.is_match(html) {
                return None;
            }
            let mut cells = CELL_RE.captures_iter(html).peekable();
            let centered =
                cells.peek().is_some() && cells.all(|cell| ALIGN_CENTER_RE.is_match(&cell[1]));
            return Some(Self::PlainTable {
                html: html.to_owned(),
                centered,
            });
        }

        let inner = &html[opening.range.end..html.rfind("</")?];
        let (summary, body) = split_summary(inner);
        let body = normalize_blocks(body.trim());
        Some(Self::Details {
            open: OPEN_ATTR_RE.is_match(&html[opening.range.clone()]),
            summary: summary.trim().to_owned(),
            sections: detail_sections(&body),
            body,
        })
    }

    /// 供跨段选区复制的纯文本。
    pub(super) fn plain_text(&self) -> String {
        match self {
            Self::PlainTable { html, .. } => strip_tags(html),
            Self::Details { summary, body, .. } => {
                format!("{}\n{}", strip_tags(summary), strip_tags(body))
            }
            Self::ImageRow(row) => row.caption.as_deref().map(strip_tags).unwrap_or_default(),
        }
    }
}

impl ImageRow {
    /// `html` 须是只装图片（其后可带说明文字）的 `<p>` 或 `<div>`，且图片都用百分比宽度。
    fn parse(html: &str) -> Option<Self> {
        if !PERCENT_WIDTH_RE.is_match(html) {
            return None;
        }
        let tags = tags(html);
        let (opening, rest) = tags.split_first()?;
        let (closing, content) = rest.split_last()?;
        if opening.range.start != 0
            || opening.closing
            || !matches!(opening.name.as_str(), "p" | "div")
            || !closing.closing
            || closing.name != opening.name
            || closing.range.end != html.len()
            || content
                .iter()
                .any(|tag| BLOCK_TAGS.contains(&tag.name.as_str()))
        {
            return None;
        }

        let mut images = Vec::new();
        let mut link: Option<&str> = None;
        let mut cursor = opening.range.end;
        let mut caption_start = cursor;
        for tag in content {
            if tag.name == "br" || !is_blank(&html[cursor..tag.range.start]) {
                break;
            }
            let source = &html[tag.range.clone()];
            match (tag.name.as_str(), tag.closing) {
                ("a", closing) => link = (!closing).then_some(source),
                ("img", _) => {
                    let image = PERCENT_WIDTH_RE.replace(source, r#"$attr$css"#);
                    let image = image.replacen("<img", r#"<img width="100%""#, 1);
                    images.push((
                        percent_width(source)?,
                        match link {
                            Some(link) => format!("{link}{image}</a>"),
                            None => image,
                        },
                    ));
                }
                _ => {}
            }
            cursor = tag.range.end;
            // Keep any opening markup belonging to the caption, but omit
            // wrappers closed around an image (including normalize_inline's span).
            if tag.name == "img" || tag.closing {
                caption_start = cursor;
            }
        }
        let caption = &html[caption_start..closing.range.start];
        // 单张撑满的图用默认排版即可；说明里还有图时交回默认排版。
        if images.is_empty()
            || (images.len() == 1 && images[0].0 >= 1.0)
            || caption.contains("<img")
        {
            return None;
        }

        let opening_html = &html[opening.range.clone()];
        let align = match ALIGN_RE.captures(opening_html) {
            Some(align) if align[1].eq_ignore_ascii_case("center") => RowAlign::Center,
            Some(_) => RowAlign::End,
            None => RowAlign::Start,
        };
        let caption = (!strip_tags(caption).is_empty()).then(|| {
            let caption = caption.trim_start();
            let caption = tags_at_start(caption, "br");
            format!("{opening_html}{caption}{}", &html[closing.range.clone()])
        });
        Some(Self {
            align,
            images,
            caption,
        })
    }
}

/// 去掉开头连续的 `name` 标签与空白。
fn tags_at_start<'a>(mut html: &'a str, name: &str) -> &'a str {
    while let Some(tag) = parse_tag(html, 0).filter(|tag| tag.name == name) {
        html = html[tag.range.end..].trim_start();
    }
    html
}

fn is_blank(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || c == ZERO_WIDTH_SPACE)
}

fn percent_width(html: &str) -> Option<f32> {
    let captures = PERCENT_WIDTH_RE.captures(html)?;
    let percent: f32 = captures
        .name("a")
        .or_else(|| captures.name("c"))?
        .as_str()
        .parse()
        .ok()?;
    (percent > 0.0).then_some((percent / 100.0).min(1.0))
}

// HTML 文字没有 TextView 源位置。只在顶层标题前分段，给每个章节独立布局边界。
fn detail_sections(body: &str) -> Vec<Range<usize>> {
    let mut sections = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for tag in tags(body) {
        if !BLOCK_TAGS.contains(&tag.name.as_str()) || tag.name == "hr" {
            continue;
        }
        if tag.closing {
            depth = depth.saturating_sub(1);
            continue;
        }
        if depth == 0
            && matches!(tag.name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
            && !body[start..tag.range.start].trim().is_empty()
        {
            sections.push(start..tag.range.start);
            start = tag.range.start;
        }
        if !body[tag.range].ends_with("/>") {
            depth += 1;
        }
    }
    sections.push(start..body.len());
    sections
}

fn split_summary(inner: &str) -> (&str, &str) {
    let mut opening: Option<Range<usize>> = None;
    for tag in tags(inner) {
        if tag.name != "summary" {
            continue;
        }
        match (&opening, tag.closing) {
            (None, false) => opening = Some(tag.range),
            (Some(open), true) => {
                return (&inner[open.end..tag.range.start], &inner[tag.range.end..])
            }
            _ => {}
        }
    }
    ("", inner)
}

pub(super) fn strip_tags(html: &str) -> String {
    let text = ANY_TAG_RE.replace_all(html, " ");
    let text = text
        .replace(ZERO_WIDTH_SPACE, "")
        .replace("&#10;", "\n")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// 规整一段不含围栏代码的正文：`<center>` 换成 `<div align="center">`；`<img>` 包进行内标签，否则
/// `TextView` 会把直接写在块里的每张图拆成单独一段；独占一块的图片补零宽空格。
pub(super) fn normalize_inline(text: &str) -> String {
    let mut edits: Vec<(Range<usize>, Cow<'_, str>)> = Vec::new();
    for tag in tags(text) {
        let html = &text[tag.range.clone()];
        let replacement = match (tag.name.as_str(), tag.closing) {
            ("center", false) => Cow::Borrowed(r#"<div align="center">"#),
            ("center", true) => Cow::Borrowed("</div>"),
            // 默认排版只对单独的图片正确处理百分比宽度，补了字符就会改走行内排版。
            ("img", false) if percent_width(html).is_none() && is_alone(text, &tag.range) => {
                Cow::Owned(format!("<span>{html}{ZERO_WIDTH_SPACE}</span>"))
            }
            ("img", false) => Cow::Owned(format!("<span>{html}</span>")),
            _ => continue,
        };
        edits.push((tag.range, replacement));
    }
    for image in MD_IMAGE_RE.find_iter(text) {
        if is_alone(text, &image.range()) {
            edits.push((image.end()..image.end(), Cow::Borrowed("\u{200B}")));
        }
    }
    edits.sort_by_key(|(range, _)| range.start);

    let mut out = String::with_capacity(text.len() + edits.len() * 16);
    let mut cursor = 0;
    for (range, replacement) in edits {
        if range.start < cursor {
            continue;
        }
        out.push_str(&text[cursor..range.start]);
        out.push_str(&replacement);
        cursor = range.end;
    }
    out.push_str(&text[cursor..]);
    out
}

/// 图片是否独占一个块；外层的链接等行内标签不算内容。
fn is_alone(text: &str, image: &Range<usize>) -> bool {
    let is_wrapper =
        |tag: &Tag| !BLOCK_TAGS.contains(&tag.name.as_str()) && !matches!(&*tag.name, "img" | "br");

    let mut before = &text[..image.start];
    while !ends_block(before) {
        match last_tag(before).filter(|tag| !tag.closing && is_wrapper(tag)) {
            Some(tag) => before = &before[..tag.range.start],
            None => return false,
        }
    }
    let mut after = &text[image.end..];
    while !starts_block(after) {
        after = after.trim_start();
        match parse_tag(after, 0).filter(|tag| tag.closing && is_wrapper(tag)) {
            Some(tag) => after = &after[tag.range.end..],
            None => return false,
        }
    }
    true
}

/// 规整整篇正文的块结构：合并被空行切断的容器，再让 `<div>` 的跨块标签各占一块。
pub(super) fn normalize_blocks(source: &str) -> String {
    let joined = join_regions(source);
    let blocks = if PERCENT_WIDTH_RE.is_match(&joined) {
        isolate_unpaired_divs(&place_percent_images(&joined))
    } else {
        isolate_unpaired_divs(&joined)
    };
    center_div_tables(blocks)
}

/// TextView 用列对齐分配表格的剩余宽度。只在 GFM 表格的分隔行补齐默认列，
/// 保留显式对齐、代码示例和单元格中的链接与图片。
fn center_div_tables(source: String) -> String {
    use markdown::mdast::Node;
    // 多数 README 只用竖线分隔导航链接，不需要再解析整篇文档。
    static DELIMITER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?m)^[ \t]*\|?[ \t]*:?-+:?[ \t]*\|").expect("valid table delimiter")
    });
    if !ALIGN_CENTER_RE.is_match(&source) || !DELIMITER.is_match(&source) {
        return source;
    }
    let Ok(Node::Root(root)) = markdown::to_mdast(&source, &markdown::ParseOptions::gfm()) else {
        return source;
    };
    static COLUMN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r":?-+:?").expect("valid GFM column"));
    let mut divs = Vec::new();
    let mut out = String::new();
    let mut cursor = 0;
    for node in root.children {
        match node {
            Node::Html(html) => {
                for tag in tags(&html.value)
                    .into_iter()
                    .filter(|tag| tag.name == "div")
                {
                    if tag.closing {
                        divs.pop();
                    } else {
                        divs.push(ALIGN_CENTER_RE.is_match(&html.value[tag.range]));
                    }
                }
            }
            Node::Table(table) if divs.last() == Some(&true) => {
                let Some(pos) = table.position else { continue };
                let start = pos.start.offset;
                let Some((header, rest)) = source[start..pos.end.offset].split_once('\n') else {
                    continue;
                };
                let delimiter = rest.lines().next().unwrap_or_default();
                let offset = start + header.len() + 1;
                for col in COLUMN
                    .find_iter(delimiter)
                    .filter(|m| !m.as_str().contains(':'))
                {
                    out.push_str(&source[cursor..offset + col.start()]);
                    out.push_str(":---:");
                    cursor = offset + col.end();
                }
            }
            _ => {}
        }
    }
    if cursor == 0 {
        return source;
    }
    out.push_str(&source[cursor..]);
    out
}

/// 让 [`ImageRow`] 独占一块，并改写 `TextView` 处理不了的百分比宽度：表格按内容决定列宽，改用
/// 固定宽度；与文字混排的图片按原始尺寸显示。两者都仍以容器宽度为上限。
fn place_percent_images(source: &str) -> String {
    let tags = tags(source);
    let regions = find_regions(source);
    let region_at = |offset: usize| {
        let ix = regions.partition_point(|region| region.end <= offset);
        regions.get(ix).filter(|region| region.start <= offset)
    };
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0;
    for (ix, tag) in tags.iter().enumerate() {
        if tag.closing || tag.range.start < cursor {
            continue;
        }
        let region = region_at(tag.range.start);
        // 折叠段落的正文展开时会再规整一次。
        if region.is_some_and(|region| source[region.start..].starts_with("<details")) {
            continue;
        }
        if region.is_none() && matches!(tag.name.as_str(), "p" | "div") {
            let row = tags[ix + 1..]
                .iter()
                .find(|next| BLOCK_TAGS.contains(&next.name.as_str()))
                .map(|end| tag.range.start..end.range.end)
                .filter(|row| ImageRow::parse(&source[row.clone()]).is_some());
            if let Some(row) = row {
                push_text(&mut out, &source[cursor..row.start]);
                separate_block(&mut out);
                let row_html = BLANK_LINES_RE.replace_all(&source[row.clone()], "\n");
                out.push_str(&row_html);
                separate_block(&mut out);
                cursor = row.end;
                continue;
            }
        }
        let html = &source[tag.range.clone()];
        let Some(percent) = percent_width(html).filter(|_| tag.name == "img") else {
            continue;
        };
        let replacement = if region.is_some() {
            let width = (percent * TABLE_IMAGE_FULL_WIDTH).round();
            PERCENT_WIDTH_RE.replace(html, |found: &regex::Captures| match found.name("css") {
                Some(before) => format!("{}width:{width}px", before.as_str()),
                None => format!(r#" width="{width}""#),
            })
        } else if !is_alone(source, &tag.range) {
            PERCENT_WIDTH_RE.replace(html, "$attr$css")
        } else {
            continue;
        };
        push_text(&mut out, &source[cursor..tag.range.start]);
        out.push_str(&replacement);
        cursor = tag.range.end;
    }
    push_text(&mut out, &source[cursor..]);
    out
}

fn join_regions(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0;
    for region in find_regions(source) {
        let before = &source[..region.start];
        let line = &before[before.rfind('\n').map_or(0, |ix| ix + 1)..];
        // 列表项与引用里的容器依赖行首前缀，合并后会脱离原有层级。
        if line.len() > 3 || !line.bytes().all(|b| b == b' ') {
            continue;
        }
        push_text(&mut out, &source[cursor..region.start]);
        if ends_block(before) {
            separate_block(&mut out);
        }
        let html = join_html(&source[region.clone()]);
        // GFM 在闭合标签后追加脚注，另起一块以保留容器边界。
        let (html, notes) = html
            .split_once("<section data-footnotes")
            .map_or((html.as_str(), None), |(body, notes)| {
                (body.trim_end(), Some(notes))
            });
        if html[1..].starts_with("table") {
            out.push_str(&break_cell_blocks(html));
        } else {
            out.push_str(html);
        }
        separate_block(&mut out);
        if let Some(notes) = notes {
            out.push_str("<section data-footnotes");
            out.push_str(notes);
            separate_block(&mut out);
        }
        cursor = region.end;
    }
    push_text(&mut out, &source[cursor..]);
    out
}

/// 把跨空行的 HTML 连同其中的 Markdown 转成一个不含空行的 HTML 块。
fn join_html(html: &str) -> String {
    let html = if BLANK_LINES_RE.is_match(html) {
        let mut options = markdown::Options::gfm();
        options.compile.allow_dangerous_html = true;
        options.compile.allow_dangerous_protocol = true;
        options.compile.gfm_tagfilter = false;
        markdown::to_html_with_options(html, &options).map_or(Cow::Borrowed(html), Cow::Owned)
    } else {
        Cow::Borrowed(html)
    };
    let html = render_list_markers(&html);
    let html = PRE_RE.replace_all(&html, |pre: &regex::Captures| pre[0].replace('\n', "&#10;"));
    BLANK_LINES_RE.replace_all(html.trim(), "\n").into_owned()
}

/// TextView ignores checkbox inputs and ordered-list start attributes.
fn render_list_markers(html: &str) -> Cow<'_, str> {
    static START: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\sstart\s*=\s*["']?(\d+)"#).unwrap());
    if !html.contains("checkbox") && !html.contains("start=") {
        return Cow::Borrowed(html);
    }
    let mut lists = Vec::<Option<u64>>::new();
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0;
    for tag in tags(html) {
        let raw = &html[tag.range.clone()];
        out.push_str(&html[cursor..tag.range.start]);
        cursor = tag.range.end;
        match (tag.name.as_str(), tag.closing) {
            ("input", false) if raw.contains("type=\"checkbox\"") => {
                out.push_str(if raw.contains(" checked") {
                    "☑"
                } else {
                    "☐"
                });
            }
            ("ol" | "ul", false) => {
                let start = START.captures(raw).and_then(|cap| cap[1].parse().ok());
                lists.push(start);
                if start.is_none() {
                    out.push_str(raw);
                }
            }
            ("ol" | "ul", true) => {
                if lists.pop().flatten().is_none() {
                    out.push_str(raw);
                }
            }
            ("li", close) if matches!(lists.last(), Some(Some(_))) => {
                if close {
                    out.push_str("</p>");
                } else if let Some(Some(next)) = lists.last_mut() {
                    out.push_str(&format!("<p>{next}. "));
                    *next = next.saturating_add(1);
                }
            }
            _ => out.push_str(raw),
        }
    }
    out.push_str(&html[cursor..]);
    Cow::Owned(out)
}

/// `TextView` 的单元格只有一个行内段落，里面的段落与列表项会连成一句；在块边界补换行。
fn break_cell_blocks(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0;
    let (mut in_cell, mut has_content, mut pending, mut bullet) = (false, false, false, false);
    for tag in tags(html) {
        let text = &html[cursor..tag.range.start];
        let block = BLOCK_TAGS.contains(&tag.name.as_str()) || tag.name == "ol";
        let starts_content = !is_blank(text) || !(block || tag.closing || tag.name == "br");
        if in_cell && starts_content {
            if pending && has_content {
                out.push_str("<br>");
            }
            if bullet {
                out.push_str("• ");
            }
            (has_content, pending, bullet) = (true, false, false);
        }
        out.push_str(text);
        out.push_str(&html[tag.range.clone()]);
        cursor = tag.range.end;
        match tag.name.as_str() {
            "td" | "th" => {
                in_cell = !tag.closing;
                (has_content, pending, bullet) = (false, false, false);
            }
            "li" if !tag.closing => (pending, bullet) = (true, true),
            _ if block => pending = true,
            _ => {}
        }
    }
    out.push_str(&html[cursor..]);
    out
}

/// `TextView` 只把独占一块的 `<div ...>` 与 `</div>` 配对，漏掉闭合会让其后全文保持居中。
fn isolate_unpaired_divs(source: &str) -> String {
    let divs: Vec<Tag> = tags(source)
        .into_iter()
        .filter(|tag| tag.name == "div")
        .collect();
    if divs.is_empty() {
        return source.to_owned();
    }
    let blanks: Vec<usize> = BLANK_LINES_RE
        .find_iter(source)
        .map(|blank| blank.end())
        .collect();
    let block_of = |tag: &Tag| blanks.partition_point(|end| *end <= tag.range.start);

    let mut unpaired: Vec<Range<usize>> = Vec::new();
    for block in divs.chunk_by(|a, b| block_of(a) == block_of(b)) {
        let mut open: Vec<Range<usize>> = Vec::new();
        for tag in block {
            if !tag.closing {
                open.push(tag.range.clone());
            } else if open.pop().is_none() {
                unpaired.push(tag.range.clone());
            }
        }
        let start = block_of(&block[0])
            .checked_sub(1)
            .map_or(0, |ix| blanks[ix]);
        // 块首唯一的未闭合标签、且块内没有别的闭合标签，`TextView` 能直接识别。
        let recognized = open.len() == 1
            && block.iter().all(|tag| !tag.closing)
            && source[start..open[0].start].trim().is_empty();
        if !recognized {
            unpaired.append(&mut open);
        }
    }
    unpaired.sort_by_key(|range| range.start);

    let mut out = String::with_capacity(source.len() + unpaired.len() * 4);
    let mut cursor = 0;
    for tag in unpaired {
        push_text(&mut out, &source[cursor..tag.start]);
        separate_block(&mut out);
        out.push_str(&source[tag.clone()]);
        separate_block(&mut out);
        cursor = tag.end;
    }
    push_text(&mut out, &source[cursor..]);
    out
}

/// 结束当前块：去掉行尾空白，留一个空行。
fn separate_block(out: &mut String) {
    out.truncate(out.trim_end().len());
    if !out.is_empty() {
        out.push_str("\n\n");
    }
}

/// 续写正文；刚分过块时跳过多余的空行，但保留首行缩进。
fn push_text(out: &mut String, text: &str) {
    if out.ends_with("\n\n") {
        let indent = text.len() - text.trim_start().len();
        out.push_str(&text[text[..indent].rfind('\n').map_or(0, |ix| ix + 1)..]);
    } else {
        out.push_str(text);
    }
}

fn has_blank_line(text: &str) -> bool {
    BLANK_LINES_RE.is_match(text)
}

fn ends_block(before: &str) -> bool {
    let trimmed = before.trim_end();
    if trimmed.is_empty() || has_blank_line(&before[trimmed.len()..]) {
        return true;
    }
    last_tag(trimmed).is_some_and(|tag| BLOCK_TAGS.contains(&tag.name.as_str()))
}

/// 正文末尾的标签；末尾空白不计。
fn last_tag(text: &str) -> Option<Tag> {
    let text = text.trim_end();
    if !text.ends_with('>') {
        return None;
    }
    let tag = parse_tag(text, text.rfind('<')?)?;
    (tag.range.end == text.len()).then_some(tag)
}

fn starts_block(after: &str) -> bool {
    let trimmed = after.trim_start();
    trimmed.is_empty()
        || has_blank_line(&after[..after.len() - trimmed.len()])
        || parse_tag(trimmed, 0).is_some_and(|tag| BLOCK_TAGS.contains(&tag.name.as_str()))
}

pub(super) fn inside_details(body: &str, offset: usize) -> bool {
    find_regions(body).iter().any(|r| {
        r.contains(&offset)
            && body[r.start..]
                .get(..8)
                .is_some_and(|name| name.eq_ignore_ascii_case("<details"))
    })
}

/// 最外层 `<table>` / `<details>` 的范围；未闭合的不计入。
fn find_regions(source: &str) -> Vec<Range<usize>> {
    let mut regions = Vec::new();
    let mut current: Option<(String, usize, usize)> = None;
    for tag in tags(source) {
        match &mut current {
            None if !tag.closing && REGION_TAGS.contains(&tag.name.as_str()) => {
                current = Some((tag.name, tag.range.start, 1));
            }
            Some((name, start, depth)) if *name == tag.name => {
                if tag.closing {
                    *depth -= 1;
                } else {
                    *depth += 1;
                }
                if *depth == 0 {
                    regions.push(*start..tag.range.end);
                    current = None;
                }
            }
            _ => {}
        }
    }
    regions
}

struct Tag {
    name: String,
    closing: bool,
    range: Range<usize>,
}

/// 解析 `start` 处的标签；属性引号内的 `>` 不结束标签。
fn parse_tag(source: &str, start: usize) -> Option<Tag> {
    let bytes = source.as_bytes();
    if bytes.get(start) != Some(&b'<') {
        return None;
    }
    let closing = bytes.get(start + 1) == Some(&b'/');
    let name_start = start + 1 + usize::from(closing);
    let name_len = bytes[name_start.min(bytes.len())..]
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric())
        .count();
    let name_end = name_start + name_len;
    if name_len == 0
        || !bytes[name_start].is_ascii_alphabetic()
        || !matches!(
            bytes.get(name_end),
            Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
        )
    {
        return None;
    }
    let mut quote = None;
    for (offset, &byte) in bytes[name_end..].iter().take(MAX_TAG_LEN).enumerate() {
        match (quote, byte) {
            (Some(open), _) if byte == open => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'>') => {
                return Some(Tag {
                    name: source[name_start..name_end].to_ascii_lowercase(),
                    closing,
                    range: start..name_end + offset + 1,
                })
            }
            _ => {}
        }
    }
    None
}

/// 正文里的全部标签，跳过围栏代码、行内代码与注释。
fn tags(source: &str) -> Vec<Tag> {
    let mut found = Vec::new();
    let mut offset = 0;
    for (is_code, segment) in super::markdown_view::split_fenced_code_segments(source) {
        let end = offset + segment.len();
        if !is_code {
            scan_tags(source, offset..end, &mut found);
        }
        offset = end;
    }
    found
}

fn scan_tags(source: &str, range: Range<usize>, found: &mut Vec<Tag>) {
    let bytes = source.as_bytes();
    let mut ix = range.start;
    while ix < range.end {
        match bytes[ix] {
            b'`' => {
                let ticks = bytes[ix..range.end]
                    .iter()
                    .take_while(|b| **b == b'`')
                    .count();
                ix = code_span_end(&source[..range.end], ix + ticks, ticks).unwrap_or(ix + ticks);
            }
            b'<' if source[ix..range.end].starts_with("<!--") => {
                ix = source[ix..range.end]
                    .find("-->")
                    .map_or(range.end, |len| ix + len + 3);
            }
            b'<' => match parse_tag(&source[..range.end], ix) {
                Some(tag) => {
                    ix = tag.range.end;
                    found.push(tag);
                }
                None => ix += 1,
            },
            _ => ix += 1,
        }
    }
}

/// 行内代码的结束位置：同段内等长的反引号串。
fn code_span_end(source: &str, from: usize, ticks: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let paragraph_end = BLANK_LINES_RE
        .find_at(source, from)
        .map_or(source.len(), |blank| blank.start());
    let mut ix = from;
    while ix < paragraph_end {
        if bytes[ix] != b'`' {
            ix += 1;
            continue;
        }
        let run = bytes[ix..paragraph_end]
            .iter()
            .take_while(|b| **b == b'`')
            .count();
        ix += run;
        if run == ticks {
            return Some(ix);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const CENTER: &str = r#"<div align="center">"#;

    #[test]
    fn centered_table_defaults_preserve_explicit_columns_and_scope() {
        let table = "| Left | 标题 | Right |\r\n| :--- | --- | ---: |";
        let src =
            format!("<DIV ALIGN='CENTER'>\n\n{table}\n\n```md\n{table}\n```\n\n</DIV>\n\n{table}");
        let normalized = normalize_blocks(&src);
        assert_eq!(normalized, src.replacen("| --- |", "| :---: |", 1));
        assert_eq!(normalize_blocks(&normalized), normalized);
    }

    #[test]
    fn images_stay_inline_and_lone_ones_get_a_zero_width_space() {
        let logo = r#"<img src="https://e.com/a.png">"#;
        for (source, expected) in [
            (format!("<p align=\"center\">{logo}</p>"), true),
            (format!("{CENTER}\n{logo}\n<h1>Title</h1></div>"), true),
            (
                format!("{CENTER}\n<a href=\"x\">\n{logo}\n</a>\n</div>"),
                true,
            ),
            (format!("<p>{logo} caption</p>"), false),
            (format!("<p>{logo}<br>caption</p>"), false),
            (format!("<p>\n{logo}\n<a href=\"x\">{logo}</a></p>"), false),
        ] {
            let normalized = normalize_inline(&source);
            assert_eq!(normalized.contains(ZERO_WIDTH_SPACE), expected, "{source}");
            assert_eq!(
                normalized.replace(ZERO_WIDTH_SPACE, ""),
                source.replace(logo, &format!("<span>{logo}</span>"))
            );
        }

        let image = "[![logo](https://e.com/a.png)](https://e.com)";
        assert_eq!(
            normalize_inline(&format!("{CENTER}\n\n{image}\n\n</div>")),
            format!("{CENTER}\n\n{image}{ZERO_WIDTH_SPACE}\n\n</div>")
        );
        for source in [
            format!("text {image} text"),
            format!("{image}\n{image}"),
            format!("`{logo}`"),
        ] {
            assert_eq!(normalize_inline(&source), source);
        }
    }

    #[test]
    fn center_tags_become_aligned_divs_outside_inline_code() {
        assert_eq!(
            normalize_inline("<CENTER>hi</center> `<center>`"),
            format!("{CENTER}hi</div> `<center>`")
        );
    }

    #[test]
    fn references_cross_details_and_table_boundaries() {
        let src = "<details>\n<summary>More</summary>\n\nSee [guide][g] and ![image][i].\n\n[home]: https://example.org\n\n</details>\n\n<table><tr><td>\n\n[guide][g]\n\n</td></tr></table>\n\n[home]\n\n[g]: https://example.org/guide\n[i]: https://example.org/i.png";
        let out = normalize_blocks(&yezi_core::services::resolve_references(src));
        assert_eq!(
            out.matches("href=\"https://example.org/guide\"").count(),
            2,
            "{out}"
        );
        assert!(out.contains("src=\"https://example.org/i.png\""), "{out}");
        assert!(out.contains("[home](https://example.org)"), "{out}");
        let notes = normalize_blocks("<details>\n\nSee [^1]\n\n[^1]: Note\n\n</details>");
        assert!(
            matches!(
                HtmlIsland::parse(notes.split("\n\n").next().unwrap()),
                Some(HtmlIsland::Details { .. })
            ),
            "{notes}"
        );
    }

    #[test]
    fn containers_split_by_blank_lines_become_one_block() {
        let source = concat!(
            "Intro\n\n<table>\n<tr>\n\n<td>\n\n**bold**\n\n</td>\n\n</tr>\n</table>\n",
            "Outro\n\n<details>\n<summary>More</summary>\n\n",
            "```sh\necho 1\n\necho 2\n```\n\n</details>\n",
        );
        let normalized = normalize_blocks(source);
        let blocks: Vec<&str> = normalized
            .split("\n\n")
            .map(str::trim)
            .filter(|block| !block.is_empty())
            .collect();
        assert_eq!(blocks.len(), 4, "{normalized}");
        assert!(blocks[1].starts_with("<table>") && blocks[1].ends_with("</table>"));
        assert!(blocks[1].contains("<strong>bold</strong>"));
        assert_eq!(blocks[2], "Outro");
        // 代码里的换行与空行都要保留。
        assert!(blocks[3].contains("echo 1&#10;&#10;echo 2"), "{normalized}");
        assert_eq!(normalize_blocks(&normalized), normalized);
    }

    #[test]
    fn percent_width_image_preserves_trailing_caption() {
        for caption in [
            "仅支持 Linux",
            "<sub>仅支持 Linux</sub>",
            r#"<a href="x">仅支持 Linux</a>"#,
        ] {
            let html = format!(
                r#"<p align="center"><img src="https://example.com/logo.png" width="40%">{caption}</p>"#
            );
            let normalized = normalize_blocks(&normalize_inline(&html));
            let row = ImageRow::parse(normalized.trim()).unwrap();
            assert_eq!(
                row.caption.unwrap(),
                format!(r#"<p align="center">{caption}</p>"#)
            );
        }
    }

    #[test]
    fn percent_width_images_become_rows_or_lose_the_percentage() {
        let img =
            |width: &str| format!(r#"<img src="https://e.com/a.png" {width} align="middle" />"#);
        let half = img(r#"width="49%""#);
        let cell = r#"<img width="100%" src="https://e.com/a.png"  align="middle" />"#;
        let source = normalize_inline(&format!(
            "<p align=\"center\">\n{half}\n<a href=\"x\">{half}</a><br />\n<sub>note</sub>\n</p>\n<p>after</p>"
        ));
        let normalized = normalize_blocks(&source);
        let (row, rest) = normalized.split_once("\n\n").unwrap();
        assert_eq!(rest.trim(), "<p>after</p>");
        assert_eq!(
            HtmlIsland::parse(row),
            Some(HtmlIsland::ImageRow(ImageRow {
                align: RowAlign::Center,
                images: vec![
                    (0.49, cell.to_owned()),
                    (0.49, format!("<a href=\"x\">{cell}</a>")),
                ],
                caption: Some("<p align=\"center\"><sub>note</sub>\n</p>".to_owned()),
            }))
        );

        // 单独撑满的图片保留百分比，也不补零宽空格。
        let full = format!("<p>{}</p>", img(r#"width="100%""#));
        let normalized = normalize_blocks(&normalize_inline(&full));
        assert!(normalized.contains(r#"width="100%""#) && !normalized.contains(ZERO_WIDTH_SPACE));
        assert_eq!(HtmlIsland::parse(&normalized), None);

        // 与文字混排时按原始尺寸，表格里换成固定宽度以撑开列。
        for (source, width) in [
            (format!("<p>text {half}</p>"), ""),
            (
                format!("<table><tr><td>{half}<br>note</td></tr></table>"),
                r#"width="235""#,
            ),
        ] {
            let normalized = normalize_blocks(&normalize_inline(&source));
            assert!(!normalized.contains('%'), "{normalized}");
            assert!(normalized.contains(width), "{normalized}");
            assert_eq!(normalized.contains("width"), !width.is_empty());
        }
    }

    #[test]
    fn blocks_inside_a_table_cell_keep_their_line_breaks() {
        assert_eq!(
            normalize_blocks(
                "<table><tr><td><h3><b>Pro</b></h3><p>One</p><ul><li>a</li><li><b>b</b></li></ul></td><td><p>x</p></td></tr></table>"
            )
            .trim(),
            "<table><tr><td><h3><b>Pro</b></h3><p><br>One</p><ul><li><br>• a</li><li><br>• <b>b</b></li></ul></td><td><p>x</p></td></tr></table>"
        );
    }

    #[test]
    fn list_fences_and_markers_survive_normalization() {
        let source = "- item\n\n    ~~~html\n    <div>\n\n    code\n\n    </div>\n    ~~~\n";
        assert_eq!(normalize_blocks(source), source);
        for (open, close) in [
            ("<details>", "</details>"),
            ("<table><tr><td>", "</td></tr></table>"),
        ] {
            let out = normalize_blocks(&format!("{open}\n\n- [x] yes\n- [ ] no\n\n7. seven\n8. eight\n\ntext\n\n    cmd1\n    cmd2\n\n{close}"));
            for needle in ["☑", "☐", "7. seven", "8. eight", "cmd1&#10;cmd2"] {
                assert!(out.contains(needle), "{needle} missing: {out}");
            }
        }
    }

    #[test]
    fn code_lists_and_unclosed_containers_stay_untouched() {
        for source in [
            "```html\n<table>\n\n<div>\n</table>\n```\n",
            "Use `<details>` and `</details>` here",
            "- item\n\n  - <details>\n\n    body\n\n    </details>\n",
            "<details>\n\nnever closed",
            "<!-- <table>\n\n</table> -->",
        ] {
            assert_eq!(normalize_blocks(source), source);
        }
    }

    #[test]
    fn unpaired_div_tags_each_get_their_own_block() {
        // 独占一块的开闭标签 TextView 自己能配对。
        let native = format!("{CENTER}\n\ntext\n\n</div>\n\nafter");
        assert_eq!(
            normalize_blocks(&native)
                .split_whitespace()
                .collect::<Vec<_>>(),
            native.split_whitespace().collect::<Vec<_>>()
        );
        let complete = format!("{CENTER}<div>a</div></div>");
        assert_eq!(normalize_blocks(&complete), complete);

        let normalized = normalize_blocks(&format!("{CENTER}\n\n<p>a</p>\n</div>\nafter"));
        assert!(normalized.contains("\n\n</div>\n\n"), "{normalized:?}");

        let normalized = normalize_blocks(&format!("<div>\n{CENTER}\n\ntext\n\n</div>\n</div>"));
        let blocks: Vec<&str> = normalized
            .split("\n\n")
            .map(str::trim)
            .filter(|block| !block.is_empty())
            .collect();
        assert_eq!(blocks, ["<div>", CENTER, "text", "</div>", "</div>"]);
    }

    #[test]
    fn islands_cover_details_and_headerless_tables_only() {
        assert_eq!(
            HtmlIsland::parse(r#"<table><tr><td align="center">a</td></tr></table>"#),
            Some(HtmlIsland::PlainTable {
                html: r#"<table><tr><td align="center">a</td></tr></table>"#.to_owned(),
                centered: true,
            })
        );
        assert!(matches!(
            HtmlIsland::parse("<table><tr><td>a</td><td align=center>b</td></tr></table>"),
            Some(HtmlIsland::PlainTable {
                centered: false,
                ..
            })
        ));
        assert_eq!(
            HtmlIsland::parse("<table><tr><th>a</th></tr></table>"),
            None
        );
        assert_eq!(HtmlIsland::parse("<p>a</p>"), None);
        assert_eq!(HtmlIsland::parse("<table></table><table></table>"), None);

        let island = HtmlIsland::parse(
            "<details open>\n<summary><b>A &amp; B</b></summary>\n<details><summary>In</summary>x</details>\n</details>",
        )
        .unwrap();
        assert_eq!(island.plain_text(), "A & B\nIn x");
        let HtmlIsland::Details {
            open,
            summary,
            body,
            ..
        } = island
        else {
            panic!("expected details");
        };
        assert!(open);
        assert_eq!(summary, "<b>A &amp; B</b>");
        assert!(matches!(
            HtmlIsland::parse(&body),
            Some(HtmlIsland::Details { open: false, .. })
        ));
    }
}
