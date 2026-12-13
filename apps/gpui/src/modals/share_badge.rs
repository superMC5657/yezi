//! 分享与 README 徽章弹窗（`ShareBadgeModal`）。
//!
//! 严格遵守：
//! - `docs/guides/notifications.md` 形态 D：复制动作仅更新按钮原地「已复制」状态与行内反馈，不触发全局 `Toast`；
//! - ADR-0025：远程徽章预览图经 `AssetImageCache` 代理落盘读取，不直接拼远程 URL 给 `img()`。

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{
    FeedbackState, InlineNotice, InlineNoticeSize, SegmentedControl, SegmentedOption, SegmentedSize,
};
use crate::i18n::{t, Locale};
use crate::modals::ModalShell;
use crate::stores::{AppStore, AssetImageCache, OpenModal, ViewType};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::share_badge::{
    build_share_badge_artifacts, ShareBadgeArtifacts, ShareBadgeKind, ShareBadgeLinkTarget,
    ShareBadgeStyle,
};
use gpui::{
    div, img, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, ClipboardItem,
    Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::path::PathBuf;
use yezi_core::forge::canonical_lookup_id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnippetKey {
    DeepLink,
    Markdown,
    Html,
}

pub struct ShareBadgeModal {
    app_store: Entity<AppStore>,
    app_id: String,
    app_name: String,
    kind: ShareBadgeKind,
    style: ShareBadgeStyle,
    link_target: ShareBadgeLinkTarget,
    copied_kind: Option<SnippetKey>,
    feedback: Entity<FeedbackState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for ShareBadgeModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// 徽章类型只看入口：广场卡片直接打开 → `Launchpad`（`yezi://launchpad/...`）；
/// 详情弹窗或其他入口 → `Catalog`（`yezi://app/...` 对任意仓库都可解析）。
/// 不以「是否在合并目录中」判断，因为合并目录包含本地库，广场条目也可能同时被收录。
pub fn resolve_share_badge_kind(
    on_launchpad_view: bool,
    opened_over_detail: bool,
) -> ShareBadgeKind {
    if on_launchpad_view && !opened_over_detail {
        ShareBadgeKind::Launchpad
    } else {
        ShareBadgeKind::Catalog
    }
}

impl ShareBadgeModal {
    pub fn new(app_store: Entity<AppStore>, app_id: String, cx: &mut Context<Self>) -> Self {
        let key = canonical_lookup_id(&app_id);
        let summary = app_store
            .read(cx)
            .full_merged_catalog_apps()
            .iter()
            .find(|a| canonical_lookup_id(&a.core.id) == key);
        let app_name = summary
            .as_ref()
            .map(|s| s.core.name.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| app_id.clone());
        let kind = {
            let store = app_store.read(cx);
            let stack = &store.navigation.modal_stack;
            // 栈顶是本弹窗自身；其下一层是否为详情决定入口来源
            let below = stack.len().checked_sub(2).and_then(|ix| stack.get(ix));
            resolve_share_badge_kind(
                store.current_view() == ViewType::Launchpad,
                matches!(below, Some(OpenModal::AppDetail { .. })),
            )
        };
        let feedback = cx.new(|_| FeedbackState::new());
        let subs = vec![cx.observe(&feedback, |_, _, cx| cx.notify())];

        let modal = Self {
            app_store,
            app_id,
            app_name,
            kind,
            style: ShareBadgeStyle::Dark,
            link_target: ShareBadgeLinkTarget::Landing,
            copied_kind: None,
            feedback,
            focus_handle: cx.focus_handle(),
            _subscriptions: subs,
        };
        modal.prefetch_preview(cx);
        modal
    }

    fn current_artifacts(&self) -> ShareBadgeArtifacts {
        build_share_badge_artifacts(
            &self.app_id,
            &self.app_name,
            self.kind,
            self.style,
            self.link_target,
            None,
        )
    }

    pub fn preview_badge_url(&self) -> String {
        self.current_artifacts().shields_badge_url
    }

    fn lookup_cached_badge_path(url: &str, cx: &App) -> Option<PathBuf> {
        AssetImageCache::try_global(cx).and_then(|cache| cache.read(cx).peek_cached(url))
    }

    pub fn cached_preview_path(&self, cx: &App) -> Option<PathBuf> {
        let url = self.preview_badge_url();
        Self::lookup_cached_badge_path(&url, cx)
    }

    pub fn set_style(&mut self, style: ShareBadgeStyle, cx: &mut Context<Self>) {
        self.style = style;
        self.prefetch_preview(cx);
        cx.notify();
    }

    pub fn set_link_target(&mut self, target: ShareBadgeLinkTarget, cx: &mut Context<Self>) {
        self.link_target = target;
        self.prefetch_preview(cx);
        cx.notify();
    }

    fn prefetch_preview(&self, cx: &mut App) {
        let badge_url = self.preview_badge_url();
        if let Some(cache) = AssetImageCache::try_global(cx) {
            cache.update(cx, |c, cx| {
                let _ = c.ensure_cached(&badge_url, None, cx);
            });
        }
    }

    pub fn copy_snippet(&mut self, snippet_key: SnippetKey, value: &str, cx: &mut Context<Self>) {
        let locale = Locale::current(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
        self.copied_kind = Some(snippet_key);
        self.feedback.update(cx, |f, cx| {
            f.show_success(t(locale, "share_badge.copied"), cx)
        });
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }
}

impl Render for ShareBadgeModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx).clone();
        let palette = &theme.palette;

        let artifacts = self.current_artifacts();
        let badge_url = artifacts.shields_badge_url.clone();
        // 只读查询；未命中或过期时仅在运行时可用且不在退避期时经 `defer` 触发重新代理，落盘后经观察者重绘
        let cache_global = AssetImageCache::try_global(cx);
        let cached_badge_path = cache_global
            .as_ref()
            .and_then(|cache| {
                let cache = cache.read(cx);
                cache.track(&badge_url, window);
                cache.peek_cached(&badge_url)
            })
            .and_then(|path| {
                crate::stores::local_image::asset_image(
                    &path,
                    cache_global.as_ref(),
                    Some(&badge_url),
                    None,
                    window,
                    cx,
                )
            });
        if cached_badge_path.is_none() && YeziGlobal::try_global(cx).is_some() {
            if let Some(cache) = cache_global {
                if cache.read(cx).should_request_cached(&badge_url) {
                    let url_for_defer = badge_url.clone();
                    cx.defer(move |cx| {
                        cache.update(cx, |c, cx| {
                            let _ = c.ensure_cached(&url_for_defer, None, cx);
                        });
                    });
                }
            }
        }

        let display_title = if self.app_name.trim().is_empty() {
            self.app_id.clone()
        } else {
            self.app_name.clone()
        };

        let header = h_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(18.0))
            .pb(px(14.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(t(locale, "share_badge.title")),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_secondary)
                            .child(t(locale, "share_badge.subtitle")),
                    ),
            )
            .child(
                Button::new("share-badge-close")
                    .ghost()
                    .xsmall()
                    .compact()
                    .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(cx);
                    })),
            )
            .into_any_element();

        let (preview_bg, pill_left_bg, pill_left_text, pill_right_bg, pill_right_text) =
            match self.style {
                ShareBadgeStyle::Light => (
                    palette.btn_primary_bg,
                    palette.btn_primary_bg,
                    palette.btn_primary_text,
                    palette.bg_card,
                    palette.text_primary,
                ),
                ShareBadgeStyle::Dark => (
                    palette.bg_canvas,
                    palette.btn_primary_bg,
                    palette.btn_primary_text,
                    palette.btn_primary_bg,
                    palette.btn_primary_text,
                ),
            };

        let preview_widget: AnyElement = if let Some(path) = cached_badge_path {
            img(path).h(px(22.0)).into_any_element()
        } else {
            h_flex()
                .h(px(22.0))
                .rounded(px(3.0))
                .overflow_hidden()
                .border_1()
                .border_color(palette.border_default)
                .text_size(theme.typography.xs)
                .font_weight(FONT_WEIGHT_MEDIUM)
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(2.0))
                        .bg(pill_left_bg)
                        .text_color(pill_left_text)
                        .child("YeZi"),
                )
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(2.0))
                        .bg(pill_right_bg)
                        .text_color(pill_right_text)
                        .child(self.app_id.clone()),
                )
                .into_any_element()
        };

        let snippets: Vec<(SnippetKey, &str, &str, String)> = vec![
            (
                SnippetKey::DeepLink,
                t(locale, "share_badge.deeplink_label"),
                t(locale, "share_badge.deeplink_hint"),
                artifacts.deep_link_url.clone(),
            ),
            (
                SnippetKey::Markdown,
                t(locale, "share_badge.markdown_label"),
                t(locale, "share_badge.markdown_hint"),
                artifacts.markdown_snippet.clone(),
            ),
            (
                SnippetKey::Html,
                t(locale, "share_badge.html_label"),
                t(locale, "share_badge.html_hint"),
                artifacts.html_snippet.clone(),
            ),
        ];

        let snippet_cards: Vec<AnyElement> = snippets
            .into_iter()
            .enumerate()
            .map(|(ix, (key, label, hint, value))| {
                let is_copied = self.copied_kind == Some(key);
                let val_copy = value.clone();
                v_flex()
                    .w_full()
                    .p(px(12.0))
                    .gap(px(6.0))
                    .rounded(theme.radii.md)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_card)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(label.to_string()),
                            )
                            .child(
                                Button::new(("share-badge-copy", ix))
                                    .when(is_copied, |b| b.primary())
                                    .when(!is_copied, |b| b.secondary())
                                    .xsmall()
                                    .icon(
                                        Icon::new(if is_copied {
                                            YeziIcon::Check
                                        } else {
                                            YeziIcon::Copy
                                        })
                                        .size(px(12.0)),
                                    )
                                    .label(SharedString::from(t(
                                        locale,
                                        if is_copied {
                                            "share_badge.copied"
                                        } else {
                                            "share_badge.copy"
                                        },
                                    )))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_snippet(key, &val_copy, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(8.0))
                            .rounded(theme.radii.sm)
                            .bg(palette.bg_input)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .font_family(theme.mono_font_family.clone())
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_primary)
                            .child(value),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(hint.to_string()),
                    )
                    .into_any_element()
            })
            .collect();

        let body = v_flex()
            .w_full()
            .p(px(20.0))
            .gap(px(14.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .text_color(palette.text_secondary)
                            .child(t(locale, "share_badge.style_label")),
                    )
                    .child(
                        SegmentedControl::new(
                            "share-badge-style-seg",
                            self.style,
                            vec![
                                SegmentedOption::new(
                                    ShareBadgeStyle::Dark,
                                    t(locale, "share_badge.style_dark"),
                                ),
                                SegmentedOption::new(
                                    ShareBadgeStyle::Light,
                                    t(locale, "share_badge.style_light"),
                                ),
                            ],
                            cx.listener(|this, val: &ShareBadgeStyle, _, cx| {
                                this.set_style(*val, cx);
                            }),
                        )
                        .size(SegmentedSize::Compact),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .text_color(palette.text_secondary)
                            .child(t(locale, "share_badge.link_target_label")),
                    )
                    .child(
                        SegmentedControl::new(
                            "share-badge-target-seg",
                            self.link_target,
                            vec![
                                SegmentedOption::new(
                                    ShareBadgeLinkTarget::Landing,
                                    t(locale, "share_badge.link_target_landing"),
                                ),
                                SegmentedOption::new(
                                    ShareBadgeLinkTarget::DeepLink,
                                    t(locale, "share_badge.link_target_deeplink"),
                                ),
                            ],
                            cx.listener(|this, val: &ShareBadgeLinkTarget, _, cx| {
                                this.set_link_target(*val, cx);
                            }),
                        )
                        .size(SegmentedSize::Compact),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(px(64.0))
                    .px(px(16.0))
                    .items_center()
                    .justify_between()
                    .rounded(theme.radii.md)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(preview_bg)
                    .child(preview_widget)
                    .child(
                        div()
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_tertiary)
                            .child(display_title),
                    ),
            )
            .children(snippet_cards)
            .into_any_element();

        let feedback_entry = self.feedback.read(cx).feedback().cloned();
        let footer = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .bg(palette.card_bg_subtle)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when_some(feedback_entry, |slot, fb| {
                        slot.child(InlineNotice::new(fb.tone, fb.text).size(InlineNoticeSize::Xs))
                    }),
            )
            .child(
                Button::new("share-badge-done-btn")
                    .debug_selector(|| "share-done".into())
                    .min_h(theme.control(30.))
                    .secondary()
                    .label(SharedString::from(t(locale, "share_badge.close")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(cx);
                    })),
            )
            .into_any_element();

        ModalShell::new("yezi-share-badge-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(600.0))
            .max_height(Some(px(680.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modals::init_keybindings;
    use crate::theme;
    use gpui::{TestAppContext, VisualTestContext};
    use gpui_component::Root;

    #[gpui::test]
    fn share_badge_modal_copies_without_writing_global_toast(cx: &mut TestAppContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let m = cx.new(|cx| ShareBadgeModal::new(st, "acme/demo".to_string(), cx));
                modal_entity = Some(m.clone());
                cx.new(|cx| Root::new(m, window, cx))
            })
            .unwrap()
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        let toast_before = cx.update(|cx| {
            store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len()
        });
        vcx.update(|_window, cx| {
            let web_base = yezi_core::config::get_project_config()
                .site
                .web_base_url
                .trim();
            let sample_snippet = format!(
                "[![YeZi](https://img.shields.io/badge/YeZi-acme%2Fdemo-111111)]({web_base})"
            );
            modal.update(cx, |m, cx| {
                m.copy_snippet(SnippetKey::Markdown, &sample_snippet, cx);
                assert_eq!(m.copied_kind, Some(SnippetKey::Markdown));
                assert!(m.feedback.read(cx).text().is_some());
            });
        });
        let toast_after = cx.update(|cx| {
            store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len()
        });
        assert_eq!(toast_after, toast_before);
    }

    #[test]
    fn share_badge_kind_follows_entry_point() {
        assert_eq!(
            resolve_share_badge_kind(true, false),
            ShareBadgeKind::Launchpad
        );
        assert_eq!(
            resolve_share_badge_kind(true, true),
            ShareBadgeKind::Catalog
        );
        assert_eq!(
            resolve_share_badge_kind(false, false),
            ShareBadgeKind::Catalog
        );
        assert_eq!(
            resolve_share_badge_kind(false, true),
            ShareBadgeKind::Catalog
        );
    }

    #[gpui::test]
    fn share_badge_modal_renders_cached_local_badge_and_falls_back_cleanly(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let dark_svg = dir.path().join("badge_dark.svg");
        let light_svg = dir.path().join("badge_light.svg");
        std::fs::write(
            &dark_svg,
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        )
        .unwrap();
        std::fs::write(
            &light_svg,
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        )
        .unwrap();

        let store = cx.update(|cx| {
            gpui_component::init(cx);
            init_keybindings(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });

        let mut modal_entity = None;
        let st = store.clone();
        let handle = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                let m = cx.new(|cx| ShareBadgeModal::new(st, "acme/demo".to_string(), cx));
                modal_entity = Some(m.clone());
                cx.new(|cx| Root::new(m, window, cx))
            })
            .unwrap()
        });
        let modal = modal_entity.unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);

        // 1. 未命中缓存：安全回退本地仿制徽章，无全局 Toast
        let dark_url = modal.read_with(&vcx, |m, cx| {
            assert!(m.cached_preview_path(cx).is_none());
            m.preview_badge_url()
        });
        let toast_before = cx.update(|cx| {
            store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len()
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // 2. 命中动态短缓存本地 SVG：preview 返回本地 PathBuf 并可渲染
        let cache = cx.update(|cx| AssetImageCache::try_global(cx).unwrap());
        cache.update(&mut vcx, |c, _| {
            assert!(c.insert_cached(&dark_url, dark_svg.clone()));
        });
        modal.read_with(&vcx, |m, cx| {
            assert_eq!(m.cached_preview_path(cx), Some(dark_svg.clone()));
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // 3. 切换风格/链接目标后更新预览 URL，未命中新风格前优雅回退，不触发 Toast
        modal.update(&mut vcx, |m, cx| {
            m.set_style(ShareBadgeStyle::Light, cx);
            m.set_link_target(ShareBadgeLinkTarget::DeepLink, cx);
        });
        let light_url = modal.read_with(&vcx, |m, cx| {
            assert!(m.cached_preview_path(cx).is_none());
            m.preview_badge_url()
        });
        assert_ne!(light_url, dark_url);
        let toast_after = cx.update(|cx| {
            store
                .read(cx)
                .toast_store()
                .unwrap()
                .read(cx)
                .toasts()
                .len()
        });
        assert_eq!(toast_after, toast_before);

        // 4. 临时文件过期或删除后自动失效回退
        cache.update(&mut vcx, |c, _| {
            assert!(c.insert_cached(&light_url, light_svg.clone()));
        });
        modal.read_with(&vcx, |m, cx| {
            assert_eq!(m.cached_preview_path(cx), Some(light_svg.clone()));
        });
        std::fs::remove_file(&light_svg).unwrap();
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
        modal.read_with(&vcx, |m, cx| {
            assert!(m.cached_preview_path(cx).is_none());
        });
    }
}
