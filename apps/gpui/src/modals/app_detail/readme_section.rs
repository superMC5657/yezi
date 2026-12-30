//! `AppDetailModal` README 区块：单卡片承载标题、常驻双语切换钮（`中文` / `EN`）、
//! 骨架加载、失败重试与复用 [`MarkdownView`] 零直连图片渲染。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{
    selectable_text, skeleton_box, status_icon, MarkdownRepoContext, MarkdownView,
    RevealOnFocus as _,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{AppDetailModal, DetailSnapshot};
use crate::stores::AssetImageCache;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::views::plugins::TextCommands;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use yezi_core::models::ReadmeVariant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadmeLang {
    ZhCn,
    EnUs,
}

impl ReadmeLang {
    pub fn from_locale(locale: Locale) -> Self {
        match locale {
            Locale::ZhCn => Self::ZhCn,
            Locale::EnUs => Self::EnUs,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }
}

pub fn pick_active_readme_markdown<'a>(
    base_markdown: &'a str,
    variants: &'a [ReadmeVariant],
    lang: ReadmeLang,
) -> &'a str {
    let target = lang.as_str();
    if let Some(found) = variants
        .iter()
        .find(|v| v.lang.eq_ignore_ascii_case(target) && !v.markdown.trim().is_empty())
    {
        return found.markdown.as_str();
    }
    base_markdown
}

/// README 区块渲染输入。
pub struct ReadmeSectionProps<'a> {
    pub(crate) nav: crate::components::markdown_view::ReadmeNavigation,
    pub(crate) repo_ctx: MarkdownRepoContext,
    pub(crate) contents: bool,
    pub(crate) commands: Entity<TextCommands>,
    pub(crate) scroll: gpui::ScrollHandle,
    pub readme: &'a crate::components::markdown_view::MarkdownDocument,
    pub variants: &'a [ReadmeVariant],
    pub active_lang: ReadmeLang,
    pub variants_loading: bool,
    pub is_loading: bool,
    pub load_error: Option<&'a str>,
    pub asset_cache: Option<Entity<AssetImageCache>>,
}

pub fn render_readme_section(
    snap: &DetailSnapshot,
    state: ReadmeSectionProps<'_>,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    let ReadmeSectionProps {
        nav,
        repo_ctx,
        contents,
        commands,
        scroll,
        readme,
        variants,
        active_lang,
        variants_loading,
        is_loading,
        load_error,
        asset_cache,
    } = state;
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx).clone();
    let palette = &theme.palette;
    // 插件结果占用正文的位置，目录对应的标题此时不在页面上。
    let replaced = commands.read(cx).replaces();

    let card = || {
        v_flex()
            .w_full()
            .min_w_0()
            .p(px(20.0))
            .gap(px(12.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_card)
    };

    if let Some(err) = load_error {
        return card()
            .child(
                v_flex()
                    .w_full()
                    .py(px(36.0))
                    .px(px(20.0))
                    .items_center()
                    .justify_center()
                    .gap(px(12.0))
                    .child(
                        h_flex()
                            .debug_selector(|| "detail-readme-error".into())
                            .items_center()
                            .justify_center()
                            .gap(px(6.0))
                            .text_size(theme.typography.md)
                            .text_color(palette.status_warning)
                            .child(
                                Icon::new(YeziIcon::AlertTriangle)
                                    .size(px(15.0))
                                    .text_color(palette.status_warning),
                            )
                            .child(selectable_text(
                                "detail-readme-load-error",
                                t_args(locale, "detail.readme.load_failed", &[("error", err)]),
                            )),
                    )
                    .child(
                        Button::new("detail-readme-retry")
                            .secondary()
                            .small()
                            .h(px(28.0))
                            .min_w(px(56.0))
                            .icon(Icon::new(YeziIcon::RotateCcw).size(px(13.0)))
                            .label(SharedString::from(t(locale, "detail.readme.retry")))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.force_refresh(cx);
                            })),
                    ),
            )
            .into_any_element();
    }

    let has_zh = variants
        .iter()
        .any(|v| v.lang.eq_ignore_ascii_case("zh-CN"));
    let has_en = variants
        .iter()
        .any(|v| v.lang.eq_ignore_ascii_case("en-US"));

    let has_content = !readme.is_empty();

    let render_lang_btn = |id: &'static str,
                           label: &'static str,
                           lang: ReadmeLang,
                           enabled: bool,
                           active: bool,
                           cx: &Context<AppDetailModal>|
     -> AnyElement {
        let disabled = !enabled || variants_loading;
        h_flex()
            .id(id)
            .card_focus(palette.focus_ring, t(locale, label))
            .tab_stop(!disabled)
            .aria_toggled(active.into())
            .h(px(28.0))
            .min_w(px(56.0))
            .px(px(10.0))
            .items_center()
            .justify_center()
            .rounded(theme.radii.sm)
            .text_size(theme.typography.sm)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .when(active, |d| {
                d.bg(palette.bg_fill_control)
                    .text_color(palette.text_primary)
            })
            .when(!active, |d| d.text_color(palette.text_secondary))
            .when(disabled, |d| d.opacity(0.45).cursor_default())
            .when(!disabled, |d| {
                d.cursor_pointer().hover(|s| {
                    if active {
                        s.bg(palette.bg_fill_control_hover)
                    } else {
                        s.bg(palette.bg_hover).text_color(palette.text_primary)
                    }
                })
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if !disabled {
                    this.set_readme_lang(lang, cx);
                }
            }))
            .child(t(locale, label))
            .reveal_on_focus()
            .into_any_element()
    };

    let zh_btn = render_lang_btn(
        "detail-readme-lang-zh",
        "readme.lang_zh",
        ReadmeLang::ZhCn,
        has_zh,
        active_lang == ReadmeLang::ZhCn,
        cx,
    );
    let en_btn = render_lang_btn(
        "detail-readme-lang-en",
        "readme.lang_en",
        ReadmeLang::EnUs,
        has_en,
        active_lang == ReadmeLang::EnUs,
        cx,
    );

    let display_desc = if locale == Locale::EnUs {
        snap.description_en
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&snap.description)
            .to_string()
    } else {
        snap.description.clone()
    };

    card()
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.md)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child("README"),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(4.0))
                        .when(
                            !replaced
                                && nav
                                    .index
                                    .headings
                                    .iter()
                                    .filter(|h| h.level > 0)
                                    .nth(1)
                                    .is_some(),
                            |row| {
                                row.child(
                                    Button::new("readme-contents")
                                        .small()
                                        .ghost()
                                        .label(t(locale, "readme.contents"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.readme_contents = !this.readme_contents;
                                            cx.notify();
                                        })),
                                )
                            },
                        )
                        .child(zh_btn)
                        .child(en_btn),
                ),
        )
        .when(has_content && !is_loading && !variants_loading, |card| {
            card.child(commands)
        })
        .when(contents && !replaced, |card| {
            card.child(
                v_flex()
                    .id("readme-outline")
                    .w_full()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .children(
                        nav.index
                            .headings
                            .iter()
                            .enumerate()
                            .filter(|(_, h)| h.level > 0)
                            .map(|(i, h)| {
                                let target = nav.clone();
                                let id = h.id.clone();
                                div()
                                    .id(("readme-heading", i))
                                    .w_full()
                                    .pl(px(12. * h.level as f32))
                                    .py(px(4.))
                                    .card_focus(palette.focus_ring, h.title.clone())
                                    .cursor_pointer()
                                    .text_color(palette.brand_primary)
                                    .hover(|s| s.bg(palette.bg_hover))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.readme_contents = false;
                                        cx.notify();
                                        let id = id.clone();
                                        let target = target.clone();
                                        let weak = cx.weak_entity();
                                        window.on_next_frame(move |_, cx| {
                                            let _ = weak.update(cx, |this, cx| {
                                                if this.readme_nav.as_ref().is_some_and(|n| {
                                                    std::rc::Rc::ptr_eq(&n.index, &target.index)
                                                }) {
                                                    target.jump(&id, &this.scroll_handle, cx);
                                                    cx.notify();
                                                }
                                            });
                                        });
                                    }))
                                    .child(h.title.clone())
                            }),
                    ),
            )
        })
        .children((!replaced).then(|| {
            if is_loading && !has_content {
                v_flex()
                    .w_full()
                    .px(px(24.0))
                    .py(px(28.0))
                    .gap(px(12.0))
                    .child(skeleton_box(relative(0.38).into(), px(24.0).into(), cx))
                    .child(skeleton_box(relative(0.95).into(), px(14.0).into(), cx))
                    .child(skeleton_box(relative(0.82).into(), px(14.0).into(), cx))
                    .child(skeleton_box(relative(0.88).into(), px(14.0).into(), cx))
                    .child(skeleton_box(relative(0.60).into(), px(14.0).into(), cx))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(6.0))
                            .mt(px(12.0))
                            .text_size(theme.typography.base)
                            .text_color(palette.text_tertiary)
                            .child(status_icon(
                                YeziIcon::LoaderCircle,
                                px(13.0),
                                Some(palette.text_tertiary),
                            ))
                            .child(t(locale, "detail.readme.loading_doc")),
                    )
                    .into_any_element()
            } else if !has_content {
                div()
                    .w_full()
                    .px(px(24.0))
                    .py(px(28.0))
                    .debug_selector(|| "detail-readme-fallback-desc".into())
                    .text_color(palette.text_tertiary)
                    .text_size(theme.typography.base)
                    .line_height(relative(1.65))
                    .child(selectable_text(
                        "detail-readme-fallback-desc",
                        &display_desc,
                    ))
                    .into_any_element()
            } else {
                let weak = cx.weak_entity();
                let mut md_view = detail_readme_markdown(readme.clone())
                    .repo_context(repo_ctx)
                    .navigate(nav, scroll, move |id, cx| {
                        let _ = weak.update(cx, |this, cx| this.open_readme_link(id, cx));
                    });
                if let Some(cache) = asset_cache {
                    md_view = md_view.asset_cache(cache);
                }
                detail_readme_body(md_view).into_any_element()
            }
        }))
        .into_any_element()
}

fn detail_readme_markdown(
    readme: crate::components::markdown_view::MarkdownDocument,
) -> MarkdownView {
    MarkdownView::new("detail-readme-markdown-view", readme).readme_layout()
}

fn detail_readme_body(markdown: MarkdownView) -> gpui::Div {
    div()
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .debug_selector(|| "detail-readme-body".into())
        .child(markdown)
}

// GPUI's debug selectors are only recorded when debug assertions are enabled.
#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use crate::{
        stores::AppStore,
        theme::{self, FontScale, UiScale},
    };
    use gpui::{
        point, size, AppContext as _, Modifiers, ScrollDelta, ScrollEvent, TestAppContext,
        VisualTestContext,
    };
    use gpui_component::Root;
    use std::sync::{Arc, Mutex};

    fn readme_window(
        cx: &mut TestAppContext,
        md: String,
    ) -> (Entity<AppDetailModal>, VisualTestContext) {
        let mut modal = None;
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            let store = AppStore::init(cx);
            let m = cx.new(|cx| AppDetailModal::new(store, "fixture/Oracle".into(), false, cx));
            m.update(cx, |m, cx| {
                m.readme = md.into();
                cx.notify();
            });
            modal = Some(m.clone());

            Root::new(m, window, cx)
        });
        (
            modal.unwrap(),
            VisualTestContext::from_window(handle.into(), cx),
        )
    }

    fn draw(vcx: &mut VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn set_fixture(modal: &Entity<AppDetailModal>, vcx: &mut VisualTestContext, md: String) {
        modal.update(vcx, |m, cx| {
            m.readme = md.into();
            m.scroll_handle().set_offset(point(px(0.), px(0.)));
            cx.notify();
        });
        draw(vcx);
        draw(vcx);
    }

    #[gpui::test]
    fn plugin_result_replaces_the_readme_and_returns_to_the_same_place(cx: &mut TestAppContext) {
        let (modal, mut vcx) = readme_window(cx, "A long paragraph.\n\n".repeat(120));
        let draw = |vcx: &mut VisualTestContext| {
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        };
        vcx.simulate_resize(size(px(1000.), px(700.)));
        modal.update(&mut vcx, |m, cx| {
            m.is_loading = false;
            m.load_error = None;
            m.app_store.update(cx, |s, cx| {
                s.plugins = Some(crate::views::plugins::tests::with_command(
                    yezi_core::services::plugins::Kind::Readme,
                ));
                cx.notify();
            });
        });
        draw(&mut vcx);
        let place = point(px(0.), px(-300.));
        modal.read_with(&vcx, |m, _| m.scroll_handle.set_offset(place));
        draw(&mut vcx);
        modal.read_with(&vcx, |m, _| assert_eq!(m.scroll_handle.offset(), place));
        let commands = modal.read_with(&vcx, |m, _| m.commands.clone());
        commands.update(&mut vcx, |c, cx| {
            c.show_result(serde_json::json!({"type":"markdown","content":"short"}), cx)
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("detail-readme-body").is_none());
        assert!(vcx.debug_bounds("plugin-output-body").is_some());
        modal.read_with(&vcx, |m, _| assert_ne!(m.scroll_handle.offset(), place));
        commands.update(&mut vcx, |c, cx| c.show_original(true, cx));
        draw(&mut vcx);
        assert!(vcx.debug_bounds("detail-readme-body").is_some());
        modal.read_with(&vcx, |m, _| assert_eq!(m.scroll_handle.offset(), place));

        // Another app starts at the top and without the previous result.
        commands.update(&mut vcx, |c, cx| c.show_original(false, cx));
        draw(&mut vcx);
        modal.update(&mut vcx, |m, cx| {
            m.reset_for_app("fixture/Next".into(), false, cx)
        });
        draw(&mut vcx);
        assert!(!commands.read_with(&vcx, |c, _| c.replaces()));
        modal.read_with(&vcx, |m, _| {
            assert_eq!(m.scroll_handle.offset(), point(px(0.), px(0.)))
        });
    }

    #[gpui::test]
    fn readme_contents_locates_duplicate_titles_in_outer_scroll(cx: &mut TestAppContext) {
        let md = format!(
            "## 安装\n\n{}\n\n## 安装\n\n:rocket: [^a]\n\n[^a]: note\n\n{}",
            "filler\n\n".repeat(50),
            "after\n\n".repeat(30)
        );
        let (modal, mut vcx) = readme_window(cx, md);
        draw(&mut vcx);
        draw(&mut vcx);
        modal.update(&mut vcx, |m, cx| {
            let nav = m.readme_nav.as_ref().unwrap();
            assert_eq!(nav.index.headings[1].id, "安装-1");
            m.open_readme_link("%E5%AE%89%E8%A3%85-1", cx);
        });
        draw(&mut vcx);
        draw(&mut vcx);
        assert!(modal.read_with(&vcx, |m, _| m.scroll_handle.offset().y) < px(-100.));
    }

    #[gpui::test]
    fn readme_preview_uses_cached_images_and_dismisses_before_detail(cx: &mut TestAppContext) {
        let url = "https://example.invalid/pic.png";
        let (modal, mut vcx) = readme_window(cx, format!("![demo]({url})"));
        let cache = vcx.update(|_, cx| cx.new(|_| AssetImageCache::with_capacity(2)));
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/brand/icons/128x128.png");
        cache.update(&mut vcx, |c, cx| c.publish_cached(url, path, cx));
        modal.update(&mut vcx, |m, cx| {
            m.asset_cache = Some(cache);
            cx.notify()
        });
        draw(&mut vcx);
        draw(&mut vcx);
        let body = vcx.debug_bounds("detail-readme-body").unwrap();
        vcx.simulate_click(
            point(body.left() + px(20.), body.top() + px(20.)),
            Modifiers::none(),
        );
        draw(&mut vcx);
        modal.update(&mut vcx, |m, cx| {
            assert!(m.preview.is_some());
            assert!(m.dismiss_readme_layer(cx));
            assert!(!m.dismiss_readme_layer(cx));
        });
        draw(&mut vcx);
        assert!(vcx.debug_bounds("detail-readme-body").is_some());
    }

    #[gpui::test]
    fn replacement_drops_a_pending_readme_index(cx: &mut TestAppContext) {
        let (modal, mut vcx) = readme_window(cx, "# Start".into());
        draw(&mut vcx);
        modal.update(&mut vcx, |m, cx| {
            m.readme = format!("# Obsolete\n\n{}", "text ".repeat(5000)).into();
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
            modal.update(cx, |m, cx| {
                assert!(m.readme_nav.as_ref().unwrap().index.headings.is_empty());
                m.readme = format!("# Current\n\n{}", "text ".repeat(5000)).into();
                cx.notify();
            });
        });
        for _ in 0..4 {
            draw(&mut vcx);
        }
        modal.read_with(&vcx, |m, _| {
            let headings = &m.readme_nav.as_ref().unwrap().index.headings;
            assert_eq!(headings.len(), 1);
            assert_eq!(headings[0].id, "current");
        });
    }

    #[gpui::test]
    fn large_readme_theme_switch_keeps_scroll_extent_and_navigation(cx: &mut TestAppContext) {
        let source = format!(
            concat!(
                "# Start\n\n{}## End\n\n<picture>",
                "<source media=\"(prefers-color-scheme: dark)\" srcset=\"https://x/night.png\">",
                "<img src=\"https://x/day.png\"></picture>"
            ),
            "paragraph line\n\n".repeat(1100)
        );
        let (modal, mut vcx) = readme_window(cx, source);
        for _ in 0..5 {
            draw(&mut vcx);
        }
        let scroll = modal.read_with(&vcx, |m, _| m.scroll_handle.clone());
        scroll.set_offset(point(px(0.), px(-3000.)));
        draw(&mut vcx);
        for (pref, expected) in [
            (theme::ThemePreference::Dark, "night.png"),
            (theme::ThemePreference::Light, "day.png"),
        ] {
            vcx.update(|window, cx| {
                theme::set_theme_preference(pref, Some(window), cx);
                window.draw(cx).clear(cx);
            });
            for _ in 0..4 {
                assert_eq!(scroll.offset().y, px(-3000.));
                draw(&mut vcx);
            }
            modal.read_with(&vcx, |m, _| {
                let nav = m.readme_nav.as_ref().unwrap();
                assert!(nav.index.pictures[0].ends_with(expected));
                assert_eq!(nav.index.headings[1].id, "end");
            });
        }
    }

    #[gpui::test]
    fn nested_target_opens_its_ancestors(cx: &mut TestAppContext) {
        let source = format!(
            concat!(
                "## First\n\n{}<details><summary>Outer</summary>\n\n",
                "{}<details><summary>Inner</summary>\n\n",
                "{}## Install\n\n</details>\n\n</details>\n\n{}"
            ),
            "before\n\n".repeat(52),
            "middle\n\n".repeat(45),
            "inner\n\n".repeat(45),
            "after\n\n".repeat(32),
        );
        let (modal, mut vcx) = readme_window(cx, source);
        draw(&mut vcx);
        draw(&mut vcx);
        assert!(vcx.debug_bounds("md-details-body").is_none());
        modal.update(&mut vcx, |m, cx| {
            assert!(m
                .readme_nav
                .as_ref()
                .unwrap()
                .index
                .headings
                .iter()
                .any(|h| h.id == "install"));
            m.open_readme_link("install", cx);
        });
        for _ in 0..5 {
            vcx.update(|window, cx| window.simulate_next_frame(cx));
            draw(&mut vcx);
        }
        let summary = vcx.debug_bounds("md-details-summary").unwrap();
        let body = vcx.debug_bounds("md-details-body").unwrap();
        assert!(body.top() > summary.top());
        let viewport = modal.read_with(&vcx, |m, _| m.scroll_handle.bounds());
        assert!(
            viewport.contains(&point(body.center().x, body.bottom() - px(20.))),
            "{viewport:?} {body:?}"
        );
    }

    #[gpui::test]
    fn gallery_retains_evicted_paths_and_duplicate_positions(cx: &mut TestAppContext) {
        let a = "https://x/a.png";
        let b = "https://x/b.png";
        let (modal, mut vcx) = readme_window(cx, format!("![a]({a})\n\n![b]({b})\n\n![a]({a})"));
        let cache = vcx.update(|_, cx| cx.new(|_| AssetImageCache::with_capacity(1)));
        modal.update(&mut vcx, |m, cx| {
            m.asset_cache = Some(cache.clone());
            cx.notify()
        });
        draw(&mut vcx);
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/brand/icons/128x128.png");
        cache.update(&mut vcx, |c, cx| {
            c.publish_cached(a, path.clone(), cx);
            c.publish_cached(b, path, cx);
        });
        draw(&mut vcx);
        modal.update(&mut vcx, |m, cx| {
            m.open_readme_link("yezi-picture-2", cx);
            assert_eq!(m.preview.as_ref().unwrap().position(), 2);
        });
        draw(&mut vcx);
        for pos in [0, 1, 2] {
            modal.update(&mut vcx, |m, cx| {
                let p = m.preview.as_mut().unwrap();
                p.next();
                assert_eq!(p.position(), pos);
                cx.notify();
            });
            draw(&mut vcx);
            assert!(cache.read_with(&vcx, |c, _| c.peek_cached(a).is_some()
                && c.peek_cached(b).is_some()));
        }
    }

    #[gpui::test]
    fn readme_banner_stays_visible_when_other_images_fill_cache(cx: &mut TestAppContext) {
        let banner = "https://example.invalid/banner.png";
        let badge = "https://example.invalid/badge.png";
        let md = format!(
            r#"<p align="center"><img src="{banner}" alt="Banner" width="180"></p>

<p align="center"><img src="{badge}" alt="Badge" height="20" width="20"></p>"#
        );
        let (modal, mut vcx) = readme_window(cx, md);
        let cache = vcx.update(|_, cx| cx.new(|_| AssetImageCache::with_capacity(1)));
        modal.update(&mut vcx, |m, cx| {
            m.asset_cache = Some(cache.clone());
            cx.notify();
        });
        let height = |vcx: &mut VisualTestContext| {
            draw(vcx);
            draw(vcx);
            vcx.debug_bounds("detail-readme-body").unwrap().size.height
        };
        let initial = height(&mut vcx);
        let publish = |url, file: &str, vcx: &mut VisualTestContext| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/brand/icons")
                .join(file);
            cache.update(vcx, |c, cx| c.publish_cached(url, path, cx));
            height(vcx)
        };
        let loaded = publish(banner, "128x128.png", &mut vcx);
        assert!(loaded > initial + px(100.), "{initial:?} -> {loaded:?}");
        let after = publish(badge, "32x32.png", &mut vcx);
        assert!(
            after > initial + px(100.),
            "banner collapsed from {loaded:?} to {after:?}"
        );
        cache.read_with(&vcx, |c, _| {
            assert!(!c.should_request_cached(banner));
            assert!(!c.should_request_cached(badge));
        });
        set_fixture(&modal, &mut vcx, "No images".into());
        cache.read_with(&vcx, |c, _| {
            assert!(c.peek_cached(banner).is_none());
            assert!(c.peek_cached(badge).is_some());
        });
    }

    fn wide_table() -> String {
        let head = "| LongOracleField ".repeat(20);
        let line = "| --- ".repeat(20);
        let row = "| OracleData ".repeat(19);
        format!("{head}|\n{line}|\n{row}| [LongOracleField](https://example.invalid/docs) |")
    }

    #[gpui::test]
    fn readme_detail_keeps_long_urls_inside_card_while_modal_scrolls(cx: &mut TestAppContext) {
        let url = format!("https://example.invalid/{}", "W".repeat(205));
        let md = format!(
            "<p align=\"center\"><a href=\"{url}\">{url}</a></p>\n\n{}\n\n[{url}]({url})\n\n```sh\ncurl {url}\n```\n\n{}",
            "Oracle示例命令".repeat(60), "More text\n\n".repeat(40)
        );
        let (modal, mut vcx) = readme_window(cx, md);
        for (width, scale) in [(1120., UiScale::Scale150), (2560., UiScale::Scale100)] {
            vcx.simulate_resize(size(px(width), px(920.)));
            vcx.update(|window, cx| {
                theme::set_ui_scale(scale, Some(window), cx);
                theme::set_font_scale(FontScale::Large, Some(window), cx);
                modal.update(cx, |m, cx| {
                    m.scroll_handle().set_offset(point(px(0.), px(0.)));
                    cx.notify();
                });
            });
            draw(&mut vcx);
            draw(&mut vcx);
            let body = vcx.debug_bounds("detail-readme-body").unwrap();
            let viewport = modal.read_with(&vcx, |m, _| m.scroll_handle().bounds());
            assert!(
                body.left() >= viewport.left() && body.right() <= viewport.right(),
                "{body:?} vs {viewport:?}"
            );
            let position = point(body.center().x, body.top() + px(20.));
            assert!(
                viewport.contains(&position),
                "{position:?} outside {viewport:?}"
            );
            vcx.simulate_event(ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(-115.))),
                ..Default::default()
            });
            draw(&mut vcx);
            assert!(modal.read_with(&vcx, |m, _| m.scroll_handle().offset().y) < px(0.));
        }
    }

    fn fixture_with_link_recorder(
        cx: &mut TestAppContext,
        md: String,
    ) -> (&mut VisualTestContext, Arc<Mutex<Option<String>>>) {
        struct Fixture {
            md: crate::components::markdown_view::MarkdownDocument,
            opened: Arc<Mutex<Option<String>>>,
        }
        impl gpui::Render for Fixture {
            fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
                let opened = self.opened.clone();
                div().w(px(360.)).child(detail_readme_body(
                    detail_readme_markdown(self.md.clone()).on_open_url(move |url, _, _| {
                        *opened.lock().unwrap() = Some(url.to_string());
                    }),
                ))
            }
        }
        let opened = Arc::new(Mutex::new(None));
        cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
        });
        let (_, vcx) = cx.add_window_view(|window, cx| {
            let fixture = cx.new(|_| Fixture {
                md: md.into(),
                opened: opened.clone(),
            });
            Root::new(fixture, window, cx)
        });
        draw(vcx);
        draw(vcx);
        (vcx, opened)
    }

    #[gpui::test]
    fn readme_detail_wrapped_markdown_link_tail_is_clickable(cx: &mut TestAppContext) {
        let url = format!("https://example.invalid/{}", "W".repeat(150));
        let (vcx, opened) = fixture_with_link_recorder(cx, format!("[{url}]({url})"));
        let body = vcx.debug_bounds("detail-readme-body").unwrap();
        assert!(body.size.height > px(50.), "fixture must wrap: {body:?}");
        // The Markdown has a single block with no trailing paragraph gap.
        // Click the first glyph on its last visual line (not the first line).
        vcx.simulate_click(
            point(body.left() + px(3.), body.bottom() - px(10.)),
            Modifiers::none(),
        );
        assert_eq!(opened.lock().unwrap().as_deref(), Some(url.as_str()));
    }

    #[gpui::test]
    fn readme_detail_wide_table_reveals_last_link_with_horizontal_wheel(cx: &mut TestAppContext) {
        let (vcx, opened) = fixture_with_link_recorder(cx, wide_table());
        let body = vcx.debug_bounds("detail-readme-body").unwrap();
        let position = point(body.right() - px(44.), body.bottom() - px(19.));
        vcx.simulate_click(position, Modifiers::none());
        assert_eq!(*opened.lock().unwrap(), None);
        vcx.simulate_event(ScrollEvent {
            position: point(body.center().x, body.top() + px(15.)),
            delta: ScrollDelta::Pixels(point(px(-8000.), px(0.))),
            ..Default::default()
        });
        draw(vcx);
        vcx.simulate_click(position, Modifiers::none());
        assert_eq!(
            opened.lock().unwrap().as_deref(),
            Some("https://example.invalid/docs"),
            "horizontal wheel must reveal final column: {body:?}"
        );
    }

    #[gpui::test]
    fn readme_detail_copies_unbroken_code_across_visual_lines(cx: &mut TestAppContext) {
        let code = format!("echo {}_tail", "W".repeat(135));
        let (modal, mut vcx) = readme_window(cx, "```sh\necho short\n```".into());
        vcx.update(|_, cx| {
            assert!(gpui_base::TextViewDefaults::global(cx).has_code_block_highlighter())
        });
        vcx.simulate_resize(size(px(1120.), px(1300.)));
        draw(&mut vcx);
        draw(&mut vcx);
        let short = vcx.debug_bounds("detail-readme-body").unwrap();
        set_fixture(&modal, &mut vcx, format!("```sh\n{code}\n```"));
        let body = vcx.debug_bounds("detail-readme-body").unwrap();
        assert_eq!(short.size.width, body.size.width);
        assert!(
            body.size.height > short.size.height + px(8.),
            "long code must occupy additional visual lines with the same padding: {body:?} versus {short:?}"
        );
        let copy = vcx.debug_bounds("detail-readme-code-copy").unwrap();
        assert!(copy.left() >= body.left() && copy.right() <= body.right());
        vcx.simulate_click(copy.center(), Modifiers::none());
        let selected = vcx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
        assert_eq!(
            selected.as_deref(),
            Some(code.as_str()),
            "one-click code copy at {body:?}"
        );
    }

    #[gpui::test]
    fn readme_detail_wraps_markdown_url_and_cjk_independently(cx: &mut TestAppContext) {
        let (modal, mut vcx) = readme_window(cx, "Placeholder".into());
        let url = format!("https://example.invalid/{}", "W".repeat(260));
        for (width, ui_scale) in [(1120., UiScale::Scale150), (2560., UiScale::Scale100)] {
            vcx.simulate_resize(size(px(width), px(1000.)));
            vcx.update(|window, cx| {
                theme::set_ui_scale(ui_scale, Some(window), cx);
                theme::set_font_scale(FontScale::Large, Some(window), cx);
            });
            for (kind, short, long) in [
                (
                    "plain Markdown link",
                    format!("[docs]({url})"),
                    format!("[{url}]({url})"),
                ),
                (
                    "centered HTML link",
                    format!("<p align=\"center\"><a href=\"{url}\">docs</a></p>"),
                    format!("<p align=\"center\"><a href=\"{url}\">{url}</a></p>"),
                ),
                (
                    "unbroken CJK",
                    "甲乙丙丁".to_string(),
                    "甲乙丙丁".repeat(130),
                ),
            ] {
                set_fixture(&modal, &mut vcx, short);
                let control = vcx.debug_bounds("detail-readme-body").unwrap();
                set_fixture(&modal, &mut vcx, long);
                let wrapped = vcx.debug_bounds("detail-readme-body").unwrap();
                let viewport = modal.read_with(&vcx, |m, _| m.scroll_handle().bounds());
                assert_eq!(control.size.width, wrapped.size.width);
                assert!(
                    wrapped.left() >= viewport.left() && wrapped.right() <= viewport.right(),
                    "{kind} at {width}px: {wrapped:?} vs {viewport:?}"
                );
                assert!(
                    wrapped.size.height > control.size.height + px(8.),
                    "{kind} at {width}px must wrap rather than clip: {wrapped:?} vs {control:?}"
                );
            }
        }
    }

    #[gpui::test]
    fn readme_detail_table_preserves_outer_vertical_scroll(cx: &mut TestAppContext) {
        let md = format!("{}\n\n{}", wide_table(), "More text\n\n".repeat(40));
        let (modal, mut vcx) = readme_window(cx, md);
        vcx.simulate_resize(size(px(1120.), px(920.)));
        draw(&mut vcx);
        draw(&mut vcx);
        let body = vcx.debug_bounds("detail-readme-body").unwrap();
        let viewport = modal.read_with(&vcx, |m, _| m.scroll_handle().bounds());
        assert!(body.left() >= viewport.left() && body.right() <= viewport.right());
        let table_position = point(body.center().x, body.top() + px(15.));
        assert!(viewport.contains(&table_position));
        let scroll_offset =
            |vcx: &VisualTestContext| modal.read_with(vcx, |m, _| m.scroll_handle().offset());
        assert_eq!(scroll_offset(&vcx), point(px(0.), px(0.)));
        vcx.simulate_event(ScrollEvent {
            position: table_position,
            delta: ScrollDelta::Pixels(point(px(-320.), px(0.))),
            ..Default::default()
        });
        draw(&mut vcx);
        assert_eq!(scroll_offset(&vcx), point(px(0.), px(0.)));
        vcx.simulate_event(ScrollEvent {
            position: table_position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-115.))),
            ..Default::default()
        });
        draw(&mut vcx);
        let offset = scroll_offset(&vcx);
        assert_eq!(offset.x, px(0.));
        assert!(
            offset.y < px(0.),
            "the table must not trap vertical wheel input"
        );
    }

    #[gpui::test]
    fn readme_detail_centers_linked_image_in_markdown_table(cx: &mut TestAppContext) {
        let link = "https://example.invalid/sponsor";
        let (vcx, opened) = fixture_with_link_recorder(
            cx,
            format!(
                "<div align=\"center\">\n\t<sup>Thanks</sup><br>\n\n\
                 | <a href=\"{link}\"><img width=64 height=64 src=\"https://example.invalid/logo.png\"><br><b>Project</b><br><sup>Info</sup></a> |\n\
                 | --- |\n\n</div>"
            ),
        );
        let body = vcx.debug_bounds("detail-readme-body").unwrap();
        let y = body.bottom() - px(80.);
        for (x, expected) in [(body.left() + px(32.), None), (body.center().x, Some(link))] {
            vcx.simulate_click(point(x, y), Modifiers::none());
            assert_eq!(
                opened.lock().unwrap().as_deref(),
                expected,
                "{body:?} at {x:?}"
            );
        }
    }

    #[gpui::test]
    fn readme_detail_centers_a_lone_linked_image(cx: &mut TestAppContext) {
        let link = "https://example.invalid/logo";
        let badge = "https://img.shields.io/badge/lone";
        let (vcx, opened) = fixture_with_link_recorder(
            cx,
            format!(
                "<div align=\"center\">\n\n<a href=\"{link}\"><img src=\"{badge}\" width=\"64\" height=\"64\"></a>\n\n</div>"
            ),
        );
        let body = vcx.debug_bounds("detail-readme-body").unwrap();
        for (x, expected) in [
            (body.left() + px(10.), None),
            (body.right() - px(10.), None),
            (body.center().x, Some(link)),
        ] {
            vcx.simulate_click(point(x, body.top() + px(32.)), Modifiers::none());
            assert_eq!(opened.lock().unwrap().as_deref(), expected, "at {x:?}");
        }
    }

    #[gpui::test]
    fn large_readme_renders_after_background_preparation(cx: &mut TestAppContext) {
        let source = "<details>\n<summary>Large</summary>\n\n".to_owned()
            + &"word ".repeat(5000)
            + "\n\n</details>";
        let (vcx, _) = fixture_with_link_recorder(cx, source);
        vcx.run_until_parked();
        draw(vcx);
        assert!(vcx.debug_bounds("md-details-summary").is_some());
    }

    #[gpui::test]
    fn deeply_nested_open_details_stop_at_plain_text(cx: &mut TestAppContext) {
        let source = "<details open>\n\n".repeat(150) + "deep\n\n" + &"</details>\n\n".repeat(150);
        let (vcx, _) = fixture_with_link_recorder(cx, source);
        assert!(vcx.debug_bounds("md-details-body").is_some());
        assert!(vcx.debug_bounds("md-details-plain").is_some());
    }

    #[gpui::test]
    fn readme_detail_details_toggle_and_keep_nested_state_apart(cx: &mut TestAppContext) {
        let (vcx, opened) = fixture_with_link_recorder(
            cx,
            concat!(
                "<details>\n<summary>Outer</summary>\n\n",
                "[inside](https://example.invalid/inside)\n\n",
                "<details>\n<summary>Inner</summary>\n\nDeep\n\n</details>\n\n</details>",
            )
            .into(),
        );
        assert!(vcx.debug_bounds("md-details-body").is_none());
        let closed = vcx.debug_bounds("detail-readme-body").unwrap();
        let summary = vcx.debug_bounds("md-details-summary").unwrap();
        vcx.simulate_click(summary.center(), Modifiers::none());
        draw(vcx);
        draw(vcx);
        let open = vcx.debug_bounds("detail-readme-body").unwrap();
        assert!(open.size.height > closed.size.height + px(30.));
        // 只展开了外层：内层正文尚未渲染，外层正文的链接可用。
        let body = vcx.debug_bounds("md-details-body").unwrap();
        vcx.simulate_click(
            point(body.left() + px(6.), body.top() + px(10.)),
            Modifiers::none(),
        );
        assert_eq!(
            opened.lock().unwrap().as_deref(),
            Some("https://example.invalid/inside")
        );
        let inner = vcx.debug_bounds("md-details-summary").unwrap();
        assert!(inner.top() > summary.bottom());
        vcx.simulate_click(inner.center(), Modifiers::none());
        draw(vcx);
        draw(vcx);
        let deep = vcx.debug_bounds("detail-readme-body").unwrap();
        assert!(deep.size.height > open.size.height + px(10.));
        vcx.simulate_click(summary.center(), Modifiers::none());
        draw(vcx);
        draw(vcx);
        assert_eq!(
            vcx.debug_bounds("detail-readme-body").unwrap().size.height,
            closed.size.height
        );
    }
}
