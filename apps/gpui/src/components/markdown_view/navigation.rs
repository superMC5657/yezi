use super::*;
use gpui::{point, Pixels, ScrollHandle};
use yezi_core::services::ReadmeHeading;

pub(super) type InternalLink = Arc<dyn Fn(&str, &mut App) + Send + Sync>;

#[derive(Default)]
pub(crate) struct ReadmeIndex {
    pub headings: Vec<ReadmeHeading>,
    pub pictures: Vec<String>,
    pub picture_links: HashMap<String, usize>,
}

#[derive(Clone)]
pub(crate) struct ReadmeNavigation {
    pub(super) state: Entity<TextViewState>,
    pub index: std::rc::Rc<ReadmeIndex>,
    pub(super) pending: std::rc::Rc<std::cell::Cell<Option<usize>>>,
}

pub(super) fn scroll_to_line(scroll: &ScrollHandle, y: Pixels, cx: &mut App) {
    let next = scroll.offset().y + scroll.bounds().top() - y + px(12.);
    scroll.set_offset(point(
        scroll.offset().x,
        next.clamp(-scroll.max_offset().y, px(0.)),
    ));
    cx.refresh_windows();
}

impl ReadmeNavigation {
    pub fn jump(&self, id: &str, scroll: &ScrollHandle, cx: &mut App) {
        let lookup = |id: &str| {
            self.index
                .headings
                .iter()
                .find(|h| h.id == id)
                .map(|h| h.offset)
        };
        let offset = lookup(id).or_else(|| urlencoding::decode(id).ok().and_then(|s| lookup(&s)));
        let Some(offset) = offset.or_else(|| (id.is_empty() || id == "top").then_some(0)) else {
            return;
        };
        self.pending.set(Some(offset));
        self.state.update(cx, |state, cx| {
            if let Some(bounds) = state.bounds_for_source_offset(offset, CaretAffinity::Downstream)
            {
                scroll_to_line(scroll, bounds.top(), cx);
            } else {
                let text = state.rendered_text();
                if let Some(range) = text.range_for_source(offset..text.source().len()) {
                    let _ = state.reveal_range(range.start..range.start, cx);
                }
            }
        });
    }
}

// 规整嵌套 HTML 会改变字节偏移。按从末尾起的锚点次序映射，排除 summary。
pub(super) fn body_offset(node: &MarkdownNode, body: &str, target: usize) -> Option<usize> {
    let range = node.source_range()?;
    if !range.contains(&target) {
        return None;
    }
    let ordinal = yezi_core::services::readme_outline(node.as_markdown())
        .iter()
        .rev()
        .position(|h| h.offset == target - range.start)?;
    yezi_core::services::readme_outline(body)
        .iter()
        .rev()
        .nth(ordinal)
        .map(|h| h.offset)
}

// TextView reports clicks on linked images. Use document-local fragment indices for
// bare images, preserving author links and never interpreting a fragment as a URL.
pub(super) fn index_readme(source: String) -> (String, ReadmeIndex) {
    use markdown::mdast::Node;
    static ITEMS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)</?a\b[^>]*>|<img\b[^>]*>").unwrap());
    let mut index = ReadmeIndex::default();
    let mut headings = yezi_core::services::readme_outline(&source);
    if !source.contains("![") && !source.contains("<img") {
        index.headings = headings;
        return (source, index);
    }
    let reserved: HashSet<_> = headings.iter().map(|h| h.id.as_str()).collect();
    let mut shifts = Vec::new();
    let mut serial = 0;
    let mut output = String::new();
    let mut cursor = 0;
    let mut linked = false;
    if let Ok(tree) = markdown::to_mdast(&source, &markdown::ParseOptions::gfm()) {
        let mut stack = vec![&tree];
        while let Some(node) = stack.pop() {
            if matches!(node, Node::Link(_) | Node::LinkReference(_)) {
                continue;
            }
            if let Some(children) = node.children() {
                stack.extend(children.iter().rev());
            }
            let Some(pos) = node.position() else { continue };
            let start = pos.start.offset;
            let end = pos.end.offset;
            let mut wrap = |from: usize, to: usize, url: &str, html: bool| {
                if !is_remote_http_url(url) || yezi_core::services::is_readme_badge(url) {
                    return;
                }
                let id = loop {
                    let id = format!("yezi-picture-{serial}");
                    serial += 1;
                    if !reserved.contains(id.as_str()) {
                        break id;
                    }
                };
                index.picture_links.insert(id.clone(), index.pictures.len());
                index.pictures.push(url.to_string());
                output.push_str(&source[cursor..from]);
                let original = &source[from..to];
                if html {
                    output.push_str(&format!(r##"<a href="#{id}">{original}</a>"##));
                } else {
                    output.push_str(&format!("[{original}](#{id})"));
                }
                cursor = to;
                shifts.push((to, output.len() - cursor));
            };
            match node {
                Node::Image(image) if !linked => wrap(start, end, &image.url, false),
                Node::Html(_) => {
                    for item in ITEMS.find_iter(&source[start..end]) {
                        let tag = item.as_str();
                        if tag.starts_with("</") {
                            linked = false;
                        } else if tag.as_bytes()[1].eq_ignore_ascii_case(&b'a') {
                            linked = true;
                        } else if !linked {
                            if let Some(url) = capture_attr(&HTML_SRC_RE, tag) {
                                wrap(
                                    start + item.start(),
                                    start + item.end(),
                                    &unescape_basic_html_entities(url),
                                    true,
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    output.push_str(&source[cursor..]);
    // 包装图片只插入链接标记。平移后续锚点，不再对整篇文档解析一次。
    let mut shifts = shifts.into_iter().peekable();
    let mut added = 0;
    for heading in &mut headings {
        while let Some((_, delta)) = shifts.next_if(|(end, _)| *end <= heading.offset) {
            added = delta;
        }
        heading.offset += added;
    }
    index.headings = headings;
    (output, index)
}

#[test]
fn only_bare_pictures_get_preview_links() {
    let (md, index) = index_readme(
        concat!(
        "[![site](https://x/logo.png)](https://x)\n\n",
        "![shot](https://x/ui.png)\n\n",
        "<a href=\"https://x\"><img src=\"https://x/a.png\"></a><img src=\"https://x/b.png\">\n\n",
        "## 你好\n\n## 你好\n"
    )
        .into(),
    );
    assert_eq!(index.pictures, ["https://x/ui.png", "https://x/b.png"]);
    assert!(md.contains("[![site](https://x/logo.png)](https://x)"));
    assert_eq!(index.headings[1].id, "你好-1");
    assert!(md[index.headings[1].offset..].starts_with("你好"));
}

#[test]
fn internal_picture_targets_do_not_shadow_authored_slugs() {
    let (md,index)=index_readme("## Yezi Picture 0\n\n![a](https://x/a.png)\n\n![b](https://x/Badges/ci.png)\n\n![c](https://x/Badge.svg)".into());
    assert_eq!(index.pictures, ["https://x/a.png"]);
    assert!(!index.picture_links.contains_key("yezi-picture-0"));
    assert!(md.contains("(#yezi-picture-1)"));
}
