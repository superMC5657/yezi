//! 可划选纯文本原语：基于 `gpui_component::text::TextView::html`（转义纯文本并包裹
//! `<textarea>` 保真空白），接入窗口级 `TextSelection` 以支持鼠标拖选、双击选词、
//! 跨区连选与 `Ctrl/Cmd+C` 复制，直接继承外层容器字号、字重、字体与前景色。

use gpui::{ClickEvent, ElementId, SharedString, Styled as _};
use gpui_component::text::TextView;

/// 单击与拖选的位移阈值（逻辑像素）：超过即视为拖选文本，不触发链接或入口跳转。
const LINK_DRAG_THRESHOLD_PX: f32 = 3.0;

/// 将纯文本转义并包裹于 `<textarea>`，避免 Markdown/HTML 语法字符被误解析，
/// 同时绕过 `gpui-base` HTML 压缩器的空白折叠，原样保留连续空格、制表符、首尾空白与换行。
fn escape_plain_text_for_html(text: &str) -> SharedString {
    let mut out = String::with_capacity(text.len() + "<textarea></textarea>".len() + 1);
    out.push_str("<textarea>");
    let mut chars = text.chars().peekable();
    // HTML5 规范会丢弃 `<textarea>` 开始标签后的首个 LF；若原文以换行开头则补写一个 LF 抵消。
    if matches!(chars.peek(), Some('\n' | '\r')) {
        out.push('\n');
    }
    while let Some(ch) = chars.next() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                out.push('\n');
            }
            _ => out.push(ch),
        }
    }
    out.push_str("</textarea>");
    out.into()
}

/// 构造可鼠标划选、支持 `Ctrl/Cmd+C` 复制的纯文本视图（自动继承外层文字样式）。
pub fn selectable_text(id: impl Into<ElementId>, text: impl AsRef<str>) -> TextView {
    TextView::html(id, escape_plain_text_for_html(text.as_ref())).selectable(true)
}

/// 构造单行不换行、可鼠标划选的纯文本视图（搭配外层 `min_w_0().overflow_hidden()` 使用）。
pub fn selectable_text_line(id: impl Into<ElementId>, text: impl AsRef<str>) -> TextView {
    selectable_text(id, text).whitespace_nowrap().max_lines(1)
}

/// 判断点击事件是否为未拖选的普通单击（供内含可划选文本的外链与入口按钮防误触）。
pub fn is_plain_link_click(event: &ClickEvent) -> bool {
    match event {
        ClickEvent::Keyboard(_) | ClickEvent::Touch(_) => true,
        ClickEvent::Mouse(mouse) => {
            if mouse.down.modifiers.shift || mouse.up.click_count > 1 {
                return false;
            }
            let dx = f32::from(mouse.up.position.x - mouse.down.position.x);
            let dy = f32::from(mouse.up.position.y - mouse.down.position.y);
            dx * dx + dy * dy <= LINK_DRAG_THRESHOLD_PX * LINK_DRAG_THRESHOLD_PX
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, MouseButton, MouseClickEvent, MouseDownEvent, MouseUpEvent, Pixels, Point};

    fn mouse_click(down: Point<Pixels>, up: Point<Pixels>, click_count: usize) -> ClickEvent {
        ClickEvent::Mouse(MouseClickEvent {
            down: MouseDownEvent {
                button: MouseButton::Left,
                position: down,
                click_count,
                ..Default::default()
            },
            up: MouseUpEvent {
                button: MouseButton::Left,
                position: up,
                click_count,
                ..Default::default()
            },
        })
    }

    #[test]
    fn escapes_html_special_chars_and_preserves_whitespace_and_newlines() {
        assert_eq!(
            escape_plain_text_for_html("  a < b & c > d\r\nline2\rline3  ").as_ref(),
            "<textarea>  a &lt; b &amp; c &gt; d\nline2\nline3  </textarea>"
        );
        assert_eq!(
            escape_plain_text_for_html("foo_bar_baz *v1.0* `code` </textarea>").as_ref(),
            "<textarea>foo_bar_baz *v1.0* `code` &lt;/textarea&gt;</textarea>"
        );
        assert_eq!(
            escape_plain_text_for_html("\nleading-lf").as_ref(),
            "<textarea>\n\nleading-lf</textarea>"
        );
    }

    #[test]
    fn plain_link_click_allows_single_click_and_blocks_drag_or_multi_click() {
        let start = gpui::point(px(100.0), px(50.0));
        assert!(is_plain_link_click(&mouse_click(
            start,
            gpui::point(px(102.0), px(51.0)),
            1,
        )));
        assert!(!is_plain_link_click(&mouse_click(
            start,
            gpui::point(px(104.0), px(50.0)),
            1,
        )));
        assert!(!is_plain_link_click(&mouse_click(start, start, 2)));
        let mut shift_click = mouse_click(start, start, 1);
        if let ClickEvent::Mouse(mouse) = &mut shift_click {
            mouse.down.modifiers.shift = true;
        }
        assert!(!is_plain_link_click(&shift_click));
        assert!(is_plain_link_click(&ClickEvent::Keyboard(
            gpui::KeyboardClickEvent::default(),
        )));
    }
}
