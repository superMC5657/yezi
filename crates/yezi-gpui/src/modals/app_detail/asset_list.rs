//! `AppDetailModal` 构建资产列表：OS/Arch 相关性排序、当前平台筛选/展开全部切换、首选资产标注与单资产直下。

use crate::assets::YeziIcon;
use crate::components::{CountBadge, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::AppDetailModal;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::{
    classify_asset_action, format_bytes, host_arch, host_os, is_product_asset_name,
    sort_assets_by_relevance, AssetActionKind,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, Context, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use yezi_core::models::ReleaseAsset;

/// 按宿主环境筛选与排序后的构建资产快照。
pub struct SortedAssetsResult {
    pub all_sorted: Vec<ReleaseAsset>,
    pub visible: Vec<ReleaseAsset>,
    pub primary: Option<ReleaseAsset>,
}

pub fn prepare_sorted_assets(
    releases: &[ReleaseAsset],
    repo_name: Option<&str>,
    selected_asset_name: Option<&str>,
    show_all_assets: bool,
) -> SortedAssetsResult {
    let os = host_os();
    let arch = host_arch();
    let products: Vec<ReleaseAsset> = releases
        .iter()
        .filter(|a| is_product_asset_name(&a.name))
        .cloned()
        .collect();
    let base = if products.is_empty() {
        releases.to_vec()
    } else {
        products
    };
    let all_sorted = sort_assets_by_relevance(&base, os, arch, repo_name);

    let host_matched: Vec<ReleaseAsset> = all_sorted
        .iter()
        .filter(|a| {
            let a_os = a.os.trim().to_ascii_lowercase();
            a_os == os || a_os == "all"
        })
        .cloned()
        .collect();

    let visible = if show_all_assets || host_matched.is_empty() {
        all_sorted.clone()
    } else {
        host_matched
    };

    let primary = selected_asset_name
        .and_then(|sel| all_sorted.iter().find(|a| a.name == sel).cloned())
        .or_else(|| all_sorted.iter().find(|a| a.recommended).cloned())
        .or_else(|| visible.first().cloned())
        .or_else(|| all_sorted.first().cloned());

    SortedAssetsResult {
        all_sorted,
        visible,
        primary,
    }
}

pub fn render_asset_list(
    app_id: &str,
    sorted: &SortedAssetsResult,
    show_all_assets: bool,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    if sorted.all_sorted.is_empty() {
        return div().into_any_element();
    }

    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let os = host_os();
    let arch = host_arch();
    let primary_name = sorted.primary.as_ref().map(|a| a.name.as_str()).unwrap_or("");
    let can_toggle = sorted.all_sorted.len() > sorted.visible.len() || show_all_assets;

    let rows: Vec<AnyElement> = sorted
        .visible
        .iter()
        .enumerate()
        .map(|(ix, asset)| {
            let is_selected = asset.name == primary_name;
            let action_kind = classify_asset_action(asset, os);
            let name_for_select = asset.name.clone();
            let name_for_dl = asset.name.clone();
            let app_id_owned = app_id.to_string();
            let has_sha = asset
                .sha256
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());

            let kind_badge = match action_kind {
                AssetActionKind::Install => t(locale, "detail.install.install"),
                AssetActionKind::Portable => "Portable",
                AssetActionKind::DownloadOnly => t(locale, "detail.install.download"),
            };

            let meta_line = t_args(
                locale,
                "detail.asset_meta",
                &[
                    ("os", &asset.os),
                    ("arch", &asset.arch),
                    ("kind", &asset.kind),
                    ("size", &format_bytes(asset.size_bytes)),
                ],
            );

            h_flex()
                .id(("detail-asset-row", ix))
                .w_full()
                .px(px(12.0))
                .py(px(8.0))
                .gap(px(10.0))
                .items_center()
                .justify_between()
                .rounded(theme.radii.md)
                .border_1()
                .border_color(if is_selected {
                    palette.brand_primary
                } else {
                    palette.border_subtle
                })
                .bg(if is_selected {
                    palette.brand_subtle
                } else {
                    palette.card_bg_subtle
                })
                .cursor_pointer()
                .hover(|s| {
                    if is_selected {
                        s
                    } else {
                        s.bg(palette.bg_hover)
                            .border_color(palette.border_highlight)
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_asset(name_for_select.clone(), cx);
                }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.0))
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .flex_wrap()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(palette.text_primary)
                                        .text_size(theme.typography.sm)
                                        .font_weight(FONT_WEIGHT_MEDIUM)
                                        .font_family(theme.mono_font_family.clone())
                                        .child(asset.name.clone()),
                                )
                                .when(asset.recommended, |row| {
                                    row.child(
                                        StatusTag::new(t(locale, "detail.asset_current"))
                                            .tone(NoticeTone::Info),
                                    )
                                })
                                .when(has_sha, |row| {
                                    row.child(
                                        StatusTag::new("SHA-256").tone(NoticeTone::Success),
                                    )
                                })
                                .child(StatusTag::new(kind_badge)),
                        )
                        .child(
                            div()
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.xs)
                                .child(meta_line),
                        ),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Button::new(("detail-asset-download", ix))
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(Icon::new(YeziIcon::Download).size(px(13.0)))
                                .tooltip(SharedString::from(t(
                                    locale,
                                    "detail.install.download_only_title",
                                )))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.app_store().update(cx, |s, cx| {
                                        s.download_asset_only(
                                            &app_id_owned,
                                            Some(name_for_dl.clone()),
                                            cx,
                                        );
                                    });
                                })),
                        )
                        .child(
                            StatusTag::new(if is_selected {
                                t(locale, "detail.asset_selected")
                            } else {
                                t(locale, "detail.asset_select")
                            })
                            .tone(NoticeTone::Info),
                        ),
                )
                .into_any_element()
        })
        .collect();

    v_flex()
        .w_full()
        .gap(px(8.0))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.md)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(t(locale, "detail.assets_title")),
                        )
                        .child(CountBadge::new(sorted.all_sorted.len()))
                        .child(
                            div()
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.xs)
                                .child(t_args(
                                    locale,
                                    "detail.asset_host_match",
                                    &[("os", os), ("arch", arch)],
                                )),
                        ),
                )
                .when(can_toggle, |row| {
                    let label = if show_all_assets {
                        t(locale, "detail.install.collapse_assets")
                    } else {
                        t(locale, "detail.install.all_assets")
                    };
                    row.child(
                        Button::new("detail-toggle-all-assets")
                            .ghost()
                            .xsmall()
                            .compact()
                            .label(SharedString::from(label))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_show_all_assets(cx);
                            })),
                    )
                }),
        )
        .child(v_flex().w_full().gap(px(6.0)).children(rows))
        .into_any_element()
}
