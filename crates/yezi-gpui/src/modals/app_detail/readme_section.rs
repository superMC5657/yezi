//! `AppDetailModal` README 区块：多语言变体切换（`get_readme_variants`）、骨架加载、失败重试与复用 [`MarkdownView`] 零直连图片渲染。

use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, MarkdownRepoContext, MarkdownView, SegmentedControl, SegmentedOption,
    SegmentedSize, SegmentedVariant,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{AppDetailModal, DetailSnapshot};
use crate::stores::AssetImageCache;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Context, Entity, IntoElement,
    ParentElement as _, SharedString, Styled as _,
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

#[allow(clippy::too_many_arguments)]
pub fn render_readme_section(
    snap: &DetailSnapshot,
    readme_markdown: &str,
    variants: &[ReadmeVariant],
    active_lang: ReadmeLang,
    is_loading: bool,
    load_error: Option<&str>,
    asset_cache: Option<Entity<AssetImageCache>>,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    if let Some(err) = load_error {
        return v_flex()
            .w_full()
            .py(px(28.0))
            .px(px(16.0))
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .rounded(theme.radii.md)
            .border_1()
            .border_color(palette.border_subtle)
            .bg(palette.card_bg_subtle)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_color(NoticeTone::Warning.colors(palette).text)
                    .text_size(theme.typography.base)
                    .child(
                        Icon::new(YeziIcon::AlertTriangle)
                            .size(px(15.0))
                            .text_color(NoticeTone::Warning.colors(palette).icon),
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
                    .icon(Icon::new(YeziIcon::RefreshCw).size(px(13.0)))
                    .label(SharedString::from(t(locale, "detail.readme.retry")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.force_refresh(cx);
                    })),
            )
            .into_any_element();
    }

    let has_zh = variants
        .iter()
        .any(|v| v.lang.eq_ignore_ascii_case("zh-CN"));
    let has_en = variants
        .iter()
        .any(|v| v.lang.eq_ignore_ascii_case("en-US"));
    let show_switcher = has_zh && has_en;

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

    let weak_entity = cx.weak_entity();

    v_flex()
        .w_full()
        .gap(px(10.0))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.md)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child("README"),
                )
                .when(show_switcher, |row| {
                    let weak = weak_entity.clone();
                    row.child(
                        SegmentedControl::new(
                            "detail-readme-lang-switch",
                            active_lang.as_str(),
                            vec![
                                SegmentedOption::new("zh-CN", t(locale, "readme.lang_zh")),
                                SegmentedOption::new("en-US", t(locale, "readme.lang_en")),
                            ],
                            move |next, _, cx| {
                                let lang = if *next == "zh-CN" {
                                    ReadmeLang::ZhCn
                                } else {
                                    ReadmeLang::EnUs
                                };
                                let _ = weak.update(cx, |modal, cx| {
                                    modal.set_readme_lang(lang, cx);
                                });
                            },
                        )
                        .size(SegmentedSize::Compact)
                        .variant(SegmentedVariant::Inset),
                    )
                }),
        )
        .child(if is_loading && !has_content {
            v_flex()
                .w_full()
                .p(px(16.0))
                .gap(px(10.0))
                .rounded(theme.radii.md)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.card_bg_subtle)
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
                .p(px(14.0))
                .rounded(theme.radii.md)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.card_bg_subtle)
                .text_color(palette.text_secondary)
                .text_size(theme.typography.sm)
                .line_height(relative(1.5))
                .child(snap.description.clone())
                .into_any_element()
        } else {
            let mut md_view =
                MarkdownView::new("detail-readme-markdown-view", active_md.to_string())
                    .repo_context(repo_ctx);
            if let Some(cache) = asset_cache {
                md_view = md_view.asset_cache(cache);
            }
            div()
                .w_full()
                .p(px(14.0))
                .rounded(theme.radii.md)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.bg_card)
                .child(md_view)
                .into_any_element()
        })
        .into_any_element()
}
