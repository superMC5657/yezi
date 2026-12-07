//! YeZi 跨视图复用的共享 GPUI UI 基础原语。

pub mod app_card;
pub mod app_icon;
pub mod count_badge;
pub mod empty_state;
pub mod feedback;
pub mod flyout_menu;
pub mod markdown_view;
pub mod segmented;
pub mod status_tag;

pub use app_card::{
    card_description, featured_grid_columns, is_app_cataloged, is_install_action_disabled,
    is_placeholder_description, localized_category_label, resolve_install_action,
    resolve_move_in_state, AppCard, AppCardVariant, AppRowList, FeaturedCardGrid,
    FeaturedGridVariant, InstallActionButton, InstallActionKind, InstallStatus, MoveInState,
    APP_ROW_GAP_PX, APP_ROW_LIST_MAX_WIDTH, FOUR_COLUMN_CONTENT_WIDTH, TWO_COLUMN_MIN_WIDTH,
};

pub use app_icon::{
    get_initials, resolve_active_local_path, AppIcon, AppIconFrame, AppIconFrameSize, CachedAvatar,
};
pub use count_badge::{format_count, CountBadge, CountLabel, COUNT_BADGE_MAX};
pub use empty_state::{EmptyState, FilterEmptyState, FilterEmptyVariant};
pub use feedback::{
    notice_icon_for_tone, skeleton_box, toast_duration, FeedbackEntry, FeedbackState,
    InlineConfirmButton, InlineConfirmState, InlineConfirmVariant, InlineNotice, InlineNoticeSize,
    InlineNoticeVariant, NoticeIcon, StatusBanner, ToastLayer, ToastMessage, ToastStore,
    INLINE_CONFIRM_TIMEOUT_MS, INLINE_INFO_DURATION_MS, INLINE_SUCCESS_DURATION_MS,
    TOAST_DURATION_ERROR_MS, TOAST_DURATION_INFO_MS, TOAST_DURATION_SUCCESS_MS,
    TOAST_DURATION_WARNING_MS, TOAST_MAX_QUEUE,
};
pub use flyout_menu::{
    apply_flyout_items, FlyoutContextMenuExt, FlyoutMenu, FlyoutMenuItem, FlyoutPopover,
};
pub use markdown_view::{
    extract_markdown_image_urls, preprocess_github_alerts, preprocess_markdown_for_render,
    resolve_markdown_image_url, validate_safe_external_url, CachedImageState,
    MarkdownRepoContext, MarkdownView, PreparedMarkdown,
};
pub use segmented::{SegmentedControl, SegmentedOption, SegmentedSize, SegmentedVariant};
pub use status_tag::{
    format_stars, is_local_library_status, resolve_verified_badge_variant, StarTag, StatusTag,
    VerifiedBadge, VerifiedBadgeSize, VerifiedBadgeVariant,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::YeziIcon;
    use crate::i18n::Locale;
    use crate::theme::{self, NoticeTone};
    use gpui::{
        div, px, size, AppContext as _, Context, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, VisualTestContext, Window,
    };
    use gpui_component::button::Button;
    use gpui_component::Root;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    /// 提取单文件中非注释、非 `#[cfg(test)]` 块的非测试源码行 `(line_no, code_without_comments, string_literals)`。
    fn extract_non_test_lines(src: &str) -> Vec<(usize, String, Vec<String>, String)> {
        let mut out = Vec::new();
        let mut in_block_comment = false;
        let mut pending_cfg_test = false;
        let mut test_brace_depth: Option<i32> = None;

        for (idx, raw_line) in src.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw_line.trim();

            if let Some(depth) = test_brace_depth.as_mut() {
                for ch in raw_line.chars() {
                    if ch == '{' {
                        *depth += 1;
                    } else if ch == '}' {
                        *depth -= 1;
                    }
                }
                if *depth <= 0 {
                    test_brace_depth = None;
                }
                continue;
            }

            if trimmed.starts_with("#[cfg(test)]") {
                pending_cfg_test = true;
                if raw_line.contains('{') {
                    let net =
                        raw_line.matches('{').count() as i32 - raw_line.matches('}').count() as i32;
                    if net > 0 {
                        test_brace_depth = Some(net);
                    }
                    pending_cfg_test = false;
                }
                continue;
            }

            if pending_cfg_test {
                if raw_line.contains('{') {
                    let net =
                        raw_line.matches('{').count() as i32 - raw_line.matches('}').count() as i32;
                    if net > 0 {
                        test_brace_depth = Some(net);
                    }
                    pending_cfg_test = false;
                } else if trimmed.ends_with(';') {
                    pending_cfg_test = false;
                }
                continue;
            }

            let mut code_chars = String::new();
            let mut string_literals = Vec::new();
            let chars: Vec<char> = raw_line.chars().collect();
            let mut i = 0;
            let mut in_string = false;
            let mut current_string = String::new();

            while i < chars.len() {
                if in_block_comment {
                    if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '/' {
                        in_block_comment = false;
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if in_string {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        current_string.push(chars[i]);
                        current_string.push(chars[i + 1]);
                        i += 2;
                        continue;
                    }
                    if chars[i] == '"' {
                        in_string = false;
                        string_literals.push(std::mem::take(&mut current_string));
                        code_chars.push('"');
                        i += 1;
                        continue;
                    }
                    current_string.push(chars[i]);
                    i += 1;
                    continue;
                }
                if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '/' {
                    break;
                }
                if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '*' {
                    in_block_comment = true;
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    in_string = true;
                    code_chars.push('"');
                    i += 1;
                    continue;
                }
                code_chars.push(chars[i]);
                i += 1;
            }

            out.push((line_no, code_chars, string_literals, trimmed.to_string()));
        }

        out
    }

    fn has_call_identifier(code: &str, name: &str) -> bool {
        let mut search_from = 0;
        while let Some(pos) = code[search_from..].find(name) {
            let abs = search_from + pos;
            let prev_ok = abs == 0
                || !code[..abs]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            let after = &code[abs + name.len()..];
            let next_non_ws = after.chars().find(|c| !c.is_whitespace());
            if prev_ok && next_non_ws == Some('(') {
                return true;
            }
            search_from = abs + name.len();
        }
        false
    }

    fn scan_adr0025_violations(rel_path: &str, src: &str) -> Vec<String> {
        let mut violations = Vec::new();
        for (line_no, code, literals, raw_trimmed) in extract_non_test_lines(src) {
            if has_call_identifier(&code, "with_http_client")
                || has_call_identifier(&code, "set_http_client")
                || code.contains("HttpClient")
            {
                violations.push(format!(
                    "{rel_path}:{line_no}: forbidden GPUI HTTP client configuration: {raw_trimmed}"
                ));
            }
            if has_call_identifier(&code, "img") {
                let has_remote_lit = literals.iter().any(|lit| {
                    let l = lit.trim().to_ascii_lowercase();
                    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("data:")
                });
                if has_remote_lit {
                    violations.push(format!(
                        "{rel_path}:{line_no}: forbidden remote/data URI passed to img(): {raw_trimmed}"
                    ));
                }
            }
        }
        violations
    }

    fn has_token_identifier(code: &str, ident: &str) -> bool {
        let mut search_from = 0;
        while let Some(pos) = code[search_from..].find(ident) {
            let abs = search_from + pos;
            let prev_ok = abs == 0
                || !code[..abs]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            let after_idx = abs + ident.len();
            let next_ok = after_idx == code.len()
                || !code[after_idx..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            if prev_ok && next_ok {
                return true;
            }
            search_from = abs + ident.len();
        }
        false
    }

    fn is_forbidden_parenthesized_count_literal(lit: &str) -> bool {
        let trimmed = lit.trim();
        trimmed.contains("({})")
            || trimmed.contains("（{}）")
            || trimmed.contains("({count})")
            || trimmed.contains("（{count}）")
            || trimmed.contains("({n})")
            || trimmed.contains("（{n}）")
    }

    fn scan_count_display_violations(rel_path: &str, src: &str) -> Vec<String> {
        const BANNED_CUSTOM_COUNT_IDENTS: &[&str] = &[
            "badge_capsule",
            "nav_badge",
            "manage_count_pill",
            "manage_filter_tab_count",
            "pending_segment_count",
            "pending_section_count",
            "segmented_count",
            "trends_count",
            "category_count_pill",
            "categories_spectrum_total",
        ];

        let mut violations = Vec::new();
        let is_count_badge_ssot = rel_path == "components/count_badge.rs";
        for (line_no, code, literals, raw_trimmed) in extract_non_test_lines(src) {
            if !is_count_badge_ssot {
                for ident in BANNED_CUSTOM_COUNT_IDENTS {
                    if has_token_identifier(&code, ident) {
                        violations.push(format!(
                            "{rel_path}:{line_no}: forbidden custom count identifier `{ident}`: {raw_trimmed}"
                        ));
                    }
                }
                if (code.contains("struct ") || code.contains("fn "))
                    && code.contains("CountBadge")
                    && !code.contains("CountBadge::")
                {
                    violations.push(format!(
                        "{rel_path}:{line_no}: custom CountBadge definition outside count_badge.rs: {raw_trimmed}"
                    ));
                }
            }

            if literals
                .iter()
                .any(|lit| is_forbidden_parenthesized_count_literal(lit))
            {
                violations.push(format!(
                    "{rel_path}:{line_no}: forbidden parenthesized count format string: {raw_trimmed}"
                ));
            }
        }
        violations
    }

    #[test]
    fn static_guard_adr0025_forbids_remote_img_urls_and_gpui_http_client() {
        let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);
        assert!(!files.is_empty());

        let mut violations = Vec::new();
        for file in files {
            let rel = file
                .strip_prefix(&src_dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let content = fs::read_to_string(&file).expect("read source file");
            violations.extend(scan_adr0025_violations(&rel, &content));
        }

        assert!(
            violations.is_empty(),
            "ADR-0025 static guard failed:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn static_guard_count_display_forbids_custom_count_badges_and_parenthesized_counts() {
        let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);
        assert!(!files.is_empty());

        let mut violations = Vec::new();
        for file in files {
            let rel = file
                .strip_prefix(&src_dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let content = fs::read_to_string(&file).expect("read source file");
            violations.extend(scan_count_display_violations(&rel, &content));
        }

        assert!(
            violations.is_empty(),
            "docs/count-display.md static guard failed:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn static_guard_detectors_catch_forbidden_patterns() {
        let adr_sample = r#"
            fn bad(cx: &mut App) {
                gpui_platform::application().with_http_client(client);
                let _ = gpui::img("https://example.com/a.png");
            }
            #[cfg(test)]
            mod tests {
                fn allowed_in_test() {
                    let _ = img("https://example.com/test.png");
                }
            }
        "#;
        let adr_hits = scan_adr0025_violations("sample.rs", adr_sample);
        assert_eq!(adr_hits.len(), 2);

        let count_sample = r#"
            fn render_tab(label: &str, count: usize) -> String {
                let _ = nav_badge(count);
                format!("{} ({})", label, count)
            }
        "#;
        let count_hits = scan_count_display_violations("views/sample.rs", count_sample);
        assert_eq!(count_hits.len(), 2);
    }

    #[gpui::test]
    fn shared_primitives_render_in_headless_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
        });

        struct PrimitivesHarness;
        impl Render for PrimitivesHarness {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(CountBadge::new(42).active(true))
                    .child(CountBadge::new(0).hide_zero(true))
                    .child(
                        CountLabel::new("Drafts", 1200)
                            .icon(YeziIcon::FileText)
                            .active(true),
                    )
                    .child(StatusTag::new("Archived"))
                    .child(StatusTag::new("Submitted").tone(NoticeTone::Info))
                    .child(VerifiedBadge::new(VerifiedBadgeVariant::Verified).id("vb-1"))
                    .child(
                        VerifiedBadge::new(VerifiedBadgeVariant::Local).size(VerifiedBadgeSize::Md),
                    )
                    .child(StarTag::new(12_400))
                    .child(
                        SegmentedControl::new(
                            "seg-demo",
                            "a",
                            vec![
                                SegmentedOption::new("a", "All").count(10),
                                SegmentedOption::new("b", "Updates")
                                    .icon(YeziIcon::RefreshCw)
                                    .count(3),
                            ],
                            |_, _, _| {},
                        )
                        .size(SegmentedSize::Compact)
                        .variant(SegmentedVariant::Inset),
                    )
                    .child(
                        FilterEmptyState::new(
                            "filter-empty-reset",
                            "No matching apps",
                            "Reset Filters",
                            |_, _, _| {},
                        )
                        .icon(YeziIcon::Search)
                        .description("Adjust platform filters to view all apps."),
                    )
                    .child(
                        FlyoutMenu::new(Button::new("flyout-trigger").label("More"))
                            .item(
                                FlyoutMenuItem::action("Refresh", |_, _, _| {})
                                    .icon(YeziIcon::RefreshCw),
                            )
                            .item(FlyoutMenuItem::separator())
                            .item(FlyoutMenuItem::action("Remove", |_, _, _| {}).danger()),
                    )
            }
        }

        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let view = cx.new(|_| PrimitivesHarness);
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap()
        });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(900.0), px(700.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}
