//! Plugin output as a small set of tags. Links and images lose their target and HTML stays text,
//! so nothing in the result can be opened or requested.
use markdown::mdast::{AlignKind, List, Node};

/// Deeper nesting is shown as plain text instead of growing the element tree.
const DEPTH: usize = 32;

pub(super) fn restricted_html(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + source.len() / 4);
    match markdown::to_mdast(source, &markdown::ParseOptions::gfm()) {
        Ok(Node::Root(root)) => {
            let mut writer = Writer { source, out };
            writer.all(&root.children, 0);
            writer.out
        }
        _ => {
            out.push_str("<p>");
            escape(source, &mut out);
            out.push_str("</p>");
            out
        }
    }
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

struct Writer<'a> {
    source: &'a str,
    out: String,
}

impl Writer<'_> {
    fn text(&mut self, text: &str) {
        escape(text, &mut self.out);
    }

    fn all(&mut self, nodes: &[Node], depth: usize) {
        for node in nodes {
            self.node(node, depth + 1);
        }
    }

    fn wrap(&mut self, tag: &str, nodes: &[Node], depth: usize) {
        self.out.push_str(&format!("<{tag}>"));
        self.all(nodes, depth);
        self.out.push_str(&format!("</{tag}>"));
    }

    fn list(&mut self, list: &List, depth: usize) {
        let tag = if list.ordered { "ol" } else { "ul" };
        match list.start.filter(|start| list.ordered && *start != 1) {
            Some(start) => self.out.push_str(&format!("<ol start=\"{start}\">")),
            None => self.out.push_str(&format!("<{tag}>")),
        }
        for item in &list.children {
            let Node::ListItem(item) = item else { continue };
            self.out.push_str("<li>");
            if let Some(checked) = item.checked {
                self.out.push_str(if checked { "☑ " } else { "☐ " });
            }
            for (i, node) in item.children.iter().enumerate() {
                match node {
                    // The first line belongs to the marker and gets no paragraph gap.
                    Node::Paragraph(p) if i == 0 => self.all(&p.children, depth + 1),
                    _ => self.node(node, depth + 2),
                }
            }
            self.out.push_str("</li>");
        }
        self.out.push_str(&format!("</{tag}>"));
    }

    fn node(&mut self, node: &Node, depth: usize) {
        if depth > DEPTH {
            let raw = node
                .position()
                .and_then(|p| self.source.get(p.start.offset..p.end.offset))
                .map_or_else(|| node.to_string(), str::to_owned);
            return self.text(&raw);
        }
        match node {
            Node::Paragraph(n) => self.wrap("p", &n.children, depth),
            Node::Heading(n) => {
                let tag = format!("h{}", n.depth.clamp(1, 6));
                self.wrap(&tag, &n.children, depth);
            }
            Node::Blockquote(n) => self.wrap("blockquote", &n.children, depth),
            Node::Strong(n) => self.wrap("strong", &n.children, depth),
            Node::Emphasis(n) => self.wrap("em", &n.children, depth),
            Node::Delete(n) => self.wrap("del", &n.children, depth),
            Node::List(n) => self.list(n, depth),
            Node::ThematicBreak(_) => self.out.push_str("<hr>"),
            Node::Break(_) => self.out.push_str("<br>"),
            Node::InlineCode(n) => {
                self.out.push_str("<code>");
                self.text(&n.value);
                self.out.push_str("</code>");
            }
            Node::Code(n) => {
                self.out.push_str("<pre><code>");
                self.text(&n.value);
                self.out.push_str("</code></pre>");
            }
            Node::Table(n) => {
                self.out.push_str("<table>");
                for (i, row) in n.children.iter().enumerate() {
                    let Node::TableRow(row) = row else { continue };
                    let tag = if i == 0 { "th" } else { "td" };
                    self.out.push_str(["<thead><tr>", "<tr>"][i.min(1)]);
                    for (column, cell) in row.children.iter().enumerate() {
                        let align = match n.align.get(column) {
                            Some(AlignKind::Center) => " align=\"center\"",
                            Some(AlignKind::Right) => " align=\"right\"",
                            _ => "",
                        };
                        self.out.push_str(&format!("<{tag}{align}>"));
                        if let Node::TableCell(cell) = cell {
                            self.all(&cell.children, depth + 2);
                        }
                        self.out.push_str(&format!("</{tag}>"));
                    }
                    self.out
                        .push_str(["</tr></thead><tbody>", "</tr>"][i.min(1)]);
                }
                self.out.push_str("</tbody></table>");
            }
            // Only the words remain. The target is dropped on purpose.
            Node::Link(n) => self.all(&n.children, depth),
            Node::LinkReference(n) => self.all(&n.children, depth),
            Node::Image(n) => self.text(&n.alt),
            Node::ImageReference(n) => self.text(&n.alt),
            Node::Definition(_) => {}
            Node::FootnoteReference(n) => self.text(&format!("[^{}]", n.identifier)),
            Node::FootnoteDefinition(n) => {
                self.out.push_str("<p>");
                self.text(&format!("[^{}] ", n.identifier));
                for node in &n.children {
                    match node {
                        Node::Paragraph(p) => self.all(&p.children, depth + 1),
                        _ => self.text(&node.to_string()),
                    }
                }
                self.out.push_str("</p>");
            }
            Node::Text(n) => self.text(&n.value),
            Node::Html(n) => {
                // Inline tags sit inside a paragraph, a block of HTML becomes one.
                let block = depth == 1;
                self.out.push_str(if block { "<p>" } else { "" });
                self.text(&n.value);
                self.out.push_str(if block { "</p>" } else { "" });
            }
            other => self.text(&other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    /// Every tag in the output must be one this module writes.
    fn checked(source: &str) -> String {
        let html = restricted_html(source);
        let allowed = Regex::new(concat!(
            r"^</?(h[1-6]|p|ul|ol|li|strong|em|del|code|pre|table|thead|tbody|tr|th|td|blockquote|hr|br)>$",
            r#"|^<(th|td) align="(center|right)">$|^<ol start="\d+">$"#
        ))
        .unwrap();
        for tag in Regex::new("<[^>]*>").unwrap().find_iter(&html) {
            assert!(allowed.is_match(tag.as_str()), "{} in {html}", tag.as_str());
        }
        html
    }

    fn words(source: &str) -> String {
        let html = checked(source);
        Regex::new("<[^>]*>")
            .unwrap()
            .replace_all(&html, "")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&amp;", "&")
            .trim()
            .to_owned()
    }

    #[test]
    fn keeps_headings_lists_emphasis_tables_and_code() {
        let html = checked(
            "# A &amp; \\*B\\*\n\n3. **one**\n4. *two* ~~three~~\n   - [x] `a<b`\n\n> q\n\n---\n\n|n|v|\n|-|:-:|\n|1|2|\n\n```js\nlet a = \"<b>\";\n```",
        );
        for part in [
            "<h1>A &amp; *B*</h1>",
            "<ol start=\"3\"><li><strong>one</strong></li>",
            "<em>two</em> <del>three</del><ul><li>☑ <code>a&lt;b</code></li></ul>",
            "<blockquote><p>q</p></blockquote><hr>",
            "<thead><tr><th>n</th><th align=\"center\">v</th></tr></thead>",
            "<tbody><tr><td>1</td><td align=\"center\">2</td></tr></tbody>",
            "<pre><code>let a = &quot;&lt;b&gt;&quot;;</code></pre>",
        ] {
            assert!(html.contains(part), "{part} missing from {html}");
        }
    }

    #[test]
    fn unsafe_input_becomes_plain_words() {
        let script = "<script>fetch(\"https://x.test\")</script>";
        let image = "a <img src=\"https://x.test/p.png\" onerror=\"run()\"> b";
        let nested = "<details open><summary>S</summary><svg onload=\"run()\"></svg></details>";
        for (source, expected) in [
            (script, script),
            (image, image),
            (nested, nested),
            ("![logo](https://x.test/p.png \"t\")", "logo"),
            ("[open](javascript:alert(1))", "open"),
            ("[open][r]\n\n[r]: https://x.test", "open"),
            ("![pic][r]\n\n[r]: https://x.test/p.png", "pic"),
            (
                "<https://x.test> https://y.test www.z.test a@b.test",
                "https://x.test https://y.test www.z.test a@b.test",
            ),
            ("[![logo](https://x.test/p.png)](https://x.test)", "logo"),
            (
                "&lt;img src=x&gt; &#60;b&#x3E; &constructor;",
                "<img src=x> <b> &constructor;",
            ),
        ] {
            assert_eq!(words(source), expected);
        }
    }

    #[test]
    fn deep_nesting_ends_as_text_and_long_tables_stay_complete() {
        let html = checked(&format!("{}inner", "> ".repeat(100)));
        assert!(html.matches("<blockquote>").count() < 40);
        assert!(html.contains("inner"));
        assert!(words(&format!("{} end", ">".repeat(3000))).contains("end"));
        let row = format!("|{}\n", "cell|".repeat(60));
        let rule = format!("|{}\n", "-|".repeat(60));
        let table = checked(&format!("{row}{rule}{}", row.repeat(200)));
        assert_eq!(table.matches("<tr>").count(), 201);
    }
}
