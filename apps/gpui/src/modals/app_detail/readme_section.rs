//! `AppDetailModal` README 区块：单卡片承载标题、常驻双语切换钮（`中文` / `EN`）、
//! 骨架加载、失败重试与复用 [`MarkdownView`] 零直连图片渲染。

use crate::assets::YeziIcon;
use crate::components::{skeleton_box, MarkdownRepoContext, MarkdownView};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{AppDetailModal, DetailSnapshot};
use crate::stores::AssetImageCache;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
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

    let card = || {
        v_flex()
            .w_full()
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
                            .child(t_args(
                                locale,
                                "detail.readme.load_failed",
                                &[("error", err)],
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

    let repo_ctx = MarkdownRepoContext::new(
        snap.owner.clone(),
        snap.repo.clone(),
        snap.forge_host
            .clone()
            .unwrap_or_else(|| "github.com".into()),
        Some(snap.id.clone()),
    );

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
                        .child(zh_btn)
                        .child(en_btn),
                ),
        )
        .child(if is_loading && !has_content {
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
                        .child(
                            Icon::new(YeziIcon::LoaderCircle)
                                .size(px(13.0))
                                .text_color(palette.text_tertiary),
                        )
                        .child(t(locale, "detail.readme.loading_doc")),
                )
                .into_any_element()
        } else if !has_content {
            div()
                .w_full()
                .px(px(24.0))
                .py(px(28.0))
                .text_color(palette.text_tertiary)
                .text_size(theme.typography.base)
                .line_height(relative(1.65))
                .child(display_desc)
                .into_any_element()
        } else {
            let mut md_view = MarkdownView::new("detail-readme-markdown-view", readme.clone())
                .repo_context(repo_ctx);
            if let Some(cache) = asset_cache {
                md_view = md_view.asset_cache(cache);
            }
            div().w_full().child(md_view).into_any_element()
        })
        .into_any_element()
}
