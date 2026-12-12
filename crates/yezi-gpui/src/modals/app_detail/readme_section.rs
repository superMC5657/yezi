//! `AppDetailModal` README 区块：单卡片承载标题、常驻双语切换钮（`中文` / `EN`）、
//! 骨架加载、失败重试与复用 [`MarkdownView`] 零直连图片渲染。

use crate::assets::YeziIcon;
use crate::components::{skeleton_box, MarkdownRepoContext, MarkdownView, StatusBanner};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{AppDetailModal, DetailSnapshot};
use crate::stores::AssetImageCache;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, px, relative, AnyElement, Context, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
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
    pub readme_markdown: &'a str,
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
        readme_markdown,
        variants,
        active_lang,
        variants_loading,
        is_loading,
        load_error,
        asset_cache,
    } = state;
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    let card = || {
        v_flex()
            .w_full()
            .p(px(20.0))
            .gap(px(12.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.card_bg_subtle)
    };

    if let Some(err) = load_error {
        return card()
            .child(
                StatusBanner::new(
                    NoticeTone::Error,
                    t_args(locale, "detail.readme.load_failed", &[("error", err)]),
                )
                .action(
                    Button::new("detail-readme-retry")
                        .secondary()
                        .xsmall()
                        .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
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

    let active_md = pick_active_readme_markdown(readme_markdown, variants, active_lang);
    let has_content = !active_md.trim().is_empty();

    let repo_ctx = MarkdownRepoContext::new(
        snap.owner.clone(),
        snap.repo.clone(),
        snap.forge_host
            .clone()
            .unwrap_or_else(|| "github.com".into()),
        Some(snap.id.clone()),
    );

    let mut zh_btn = Button::new("detail-readme-lang-zh")
        .xsmall()
        .min_w(px(52.0))
        .disabled(!has_zh || variants_loading)
        .label(SharedString::from(t(locale, "readme.lang_zh")))
        .on_click(cx.listener(|this, _, _, cx| {
            this.set_readme_lang(ReadmeLang::ZhCn, cx);
        }));
    zh_btn = if active_lang == ReadmeLang::ZhCn {
        zh_btn.secondary()
    } else {
        zh_btn.ghost()
    };

    let mut en_btn = Button::new("detail-readme-lang-en")
        .xsmall()
        .min_w(px(52.0))
        .disabled(!has_en || variants_loading)
        .label(SharedString::from(t(locale, "readme.lang_en")))
        .on_click(cx.listener(|this, _, _, cx| {
            this.set_readme_lang(ReadmeLang::EnUs, cx);
        }));
    en_btn = if active_lang == ReadmeLang::EnUs {
        en_btn.secondary()
    } else {
        en_btn.ghost()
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
                .py(px(8.0))
                .gap(px(10.0))
                .child(skeleton_box(px(160.0).into(), px(20.0).into(), cx))
                .child(skeleton_box(px(520.0).into(), px(14.0).into(), cx))
                .child(skeleton_box(px(460.0).into(), px(14.0).into(), cx))
                .child(skeleton_box(px(380.0).into(), px(14.0).into(), cx))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .mt(px(4.0))
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_tertiary)
                        .child(
                            Icon::new(YeziIcon::LoaderCircle)
                                .size(px(12.0))
                                .text_color(palette.text_tertiary),
                        )
                        .child(t(locale, "detail.readme.loading_doc")),
                )
                .into_any_element()
        } else if !has_content {
            div()
                .w_full()
                .py(px(6.0))
                .text_color(palette.text_secondary)
                .text_size(theme.typography.sm)
                .line_height(relative(1.6))
                .child(snap.description.clone())
                .into_any_element()
        } else {
            let mut md_view =
                MarkdownView::new("detail-readme-markdown-view", active_md.to_string())
                    .repo_context(repo_ctx);
            if let Some(cache) = asset_cache {
                md_view = md_view.asset_cache(cache);
            }
            div().w_full().child(md_view).into_any_element()
        })
        .into_any_element()
}
